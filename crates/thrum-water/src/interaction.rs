//! Body-following interaction waves. The GPU owns height and potential, and the
//! renderer and body query sample the same committed endpoint buffers.
pub(crate) mod air;
pub(crate) mod course;
mod crossing;
mod entry;
pub(crate) mod gpu;
mod grid;
pub use grid::DENSITY;
pub(crate) use grid::MAX_TICKS;
use grid::{
    CELL_METRES, CELLS, FAR, FINE, FINE_TICKS, GRAVITY, GRID_CELLS, GRID_WIDTH, NEAR, SIDE, spacing,
};
mod outline;
mod regions;
mod returning;
mod static_dent;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

pub use entry::Entry;
use thrum_water_model::Impulse;

/// Registered budget for interaction wave sources and regional solves.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Number of body reactions admitted per tick.
    pub bodies: u32,
    /// Number of impulses admitted per tick.
    pub impulses: u32,
    /// Number of region, depth and carriage current combinations solved by each level.
    pub solves: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bodies: 16,
            impulses: 32,
            solves: 16,
        }
    }
}

/// A Gaussian pressure footprint, with its scales along the hull axes.
#[derive(Clone, Copy, Debug)]
pub struct BodyPressure {
    /// Stable body ID, shared with the query.
    pub id: u32,
    /// World x/z, metres.
    pub place: [f64; 2],
    /// Forward-axis angle from world x toward world z, radians.
    pub heading: f64,
    /// Longitudinal and lateral standard deviations, metres.
    pub footprint: [f64; 2],
    /// Vertical reaction returned by the game's water force, newtons.
    pub force: f64,
}

/// A uniformly loaded rectangular bottom. Each edge is spread by a
/// unit-area triangular filter, retaining the reaction at every width.
#[derive(Clone, Copy, Debug)]
pub struct Waterplane {
    /// Stable query body ID.
    pub id: u32,
    /// Centre on the sea in world x/z metres.
    pub place: [f64; 2],
    /// Angle from world x toward world z, radians.
    pub heading: f64,
    /// Loaded half length and half beam, metres.
    pub half_extent: [f64; 2],
    /// Radius of the edge transition on each axis, metres. Must be positive.
    pub spread: f64,
    /// Total vertical reaction, newtons.
    pub force: f64,
}

#[derive(Clone, Copy, Default)]
struct Load {
    spread: f64,
    excess: f64,
    velocity: [f64; 2],
}

#[derive(Default)]
struct Page {
    follow: Option<u32>,
    bodies: Vec<BodyPressure>,
    planes: BTreeMap<u32, Load>,
    refused_bodies: u64,
}

#[derive(Clone, Copy)]
struct Footprint {
    axis: [f32; 2],
    width: [f32; 2],
}

/// How an object transfers momentum at its contact with the surface.
#[derive(Clone, Copy, Debug)]
pub enum Collision {
    /// Lost horizontal momentum in world x/z, in newton seconds.
    /// Use zero for a vertical strike that does not entrain a cavity.
    Oblique([f64; 2]),
    /// Vertical entry with room for an air cavity. The solid radius
    /// in metres can differ from the width of the pressure footprint.
    Sphere(f64),
}

// Both lobes of an entry are one source for capacity, regional
// admission and projection. A rejected source cannot leave a lone lobe.
/// Origin of the spray, independent of the tick-averaged wave load.
#[derive(Clone, Copy)]
pub(crate) struct SprayPath {
    pub place: [f64; 2],
    pub remaining: Option<f32>,
    // Positive z: travel XZ, elapsed seconds, normalized pressure time.
    // Negative z: horizontal half-axis, minus half-width, corner support.
    pub travel: [f32; 4],
}

#[derive(Clone, Copy)]
pub(crate) struct Kick {
    pub impulse: Impulse,
    couple: Option<[f32; 2]>,
    footprint: Option<Footprint>,
    spray_vertical: f64,
    air: air::intake::Intake,
    volume: f64,
    spray_path: Option<SprayPath>,
    horizontal: [f64; 2],
    pub(crate) cavity: f32,
    // Fraction of the tick after a resolved contact. None integrates a whole tick.
    pub(crate) remaining: Option<f32>,
    pub work_j: f64,
}

impl Kick {
    pub(crate) fn impact(impulse: Impulse, work_j: f64) -> Self {
        Self {
            impulse,
            couple: None,
            footprint: None,
            spray_vertical: impulse.vertical,
            air: air::intake::Intake::Splash,
            volume: 0.,
            spray_path: None,
            horizontal: [0.; 2],
            cavity: 0.,
            remaining: None,
            work_j,
        }
    }

    // The column above the water and the moving air below it both
    // use this onset. Match foam/cavity.wgsl at the resolved opening.
    fn seal_time(&self) -> f64 {
        1.86 * (f64::from(self.cavity) / thrum_water_model::GRAVITY).sqrt()
    }

    fn launch_speed(&self, momentum: f64) -> f64 {
        let displaced = thrum_water_model::WATER_DENSITY * std::f64::consts::TAU / 3.
            * self.impulse.radius.max(0.02).powi(3);
        let mass = (0.5 * momentum / self.work_j * momentum).min(displaced);
        (self.work_j / mass.max(0.0001)).sqrt().min(8.)
    }

    pub(crate) fn spray_path(self) -> SprayPath {
        self.spray_path.unwrap_or(SprayPath {
            place: self.impulse.place,
            remaining: self.remaining,
            travel: [0.; 4],
        })
    }

    /// The parcel tag has 64 free integer values above 192. Use the
    /// integer for the share of the launch speed travelling across the
    /// surface, and the fractional turn for its bearing. Zero leaves
    /// the fraction free for the ordinary radial burst's random seed.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "spray inputs are bounded GPU data"
    )]
    pub(crate) fn spray(&self) -> (f32, f32) {
        let [x, z] = self.horizontal;
        let across = x.hypot(z);
        let speed_impulse = across.hypot(self.spray_vertical);
        let tag = if across > 0. {
            let code = (63. * across / speed_impulse).round();
            let turn = (z.atan2(x) / std::f64::consts::TAU).rem_euclid(1.);
            if code > 0. {
                code + turn.min(1. - 1. / 65536.)
            } else {
                0.
            }
        } else {
            0.
        };
        (speed_impulse.min(f64::from(f32::MAX)) as f32, tag as f32)
    }
}

#[derive(Default)]
struct ImpulsePage {
    impulses: Vec<Kick>,
    impulse_ids: BTreeSet<u64>,
    refused_impulses: u64,
}

#[derive(Default)]
struct Pages {
    bodies: BTreeMap<u64, Page>,
    impulses: BTreeMap<u64, ImpulsePage>,
    retired_through: Option<u64>,
}

impl Pages {
    fn retire_impulses(&mut self, tick: u64, reseek: bool) {
        if reseek {
            self.impulses.clear();
        } else {
            while self
                .impulses
                .first_key_value()
                .is_some_and(|(&first, _)| first <= tick)
            {
                self.impulses.pop_first();
            }
        }
        self.retired_through = Some(tick);
    }
}

/// Tick pages of forces and impulses. Posting the same tick replaces its page
/// of body reactions and keeps one impulse per stable ID.
#[derive(Clone)]
pub struct Mailbox {
    limits: Limits,
    fine: bool,
    focus: Option<[f64; 2]>,
    pages: Arc<Mutex<Pages>>,
}

impl Entry {
    /// Post once per tick with step seconds and the local x/z current in m/s.
    /// A break in contact drops unspent work. Repeating a tick is harmless.
    pub fn post(
        &mut self,
        to: &Mailbox,
        tick: u64,
        dt: f64,
        contact: crate::foam::Contact,
        current: [f64; 2],
    ) {
        self.advance(
            tick,
            dt,
            contact,
            current,
            to.spacing()[NEAR],
            |impulse, direction| {
                to.post_kick(Kick {
                    couple: Some(direction),
                    ..Kick::impact(impulse, 0.)
                });
            },
        );
    }
}

impl Mailbox {
    pub(super) fn new(limits: Limits, fine: bool, focus: Option<[f64; 2]>) -> Self {
        Self {
            limits,
            fine,
            focus,
            pages: Arc::default(),
        }
    }

    fn spacing(&self) -> [f32; 3] {
        spacing(self.focus.is_some())
    }

    /// Post the reactions for this tick and optionally name the body the windows follow.
    /// A fixed [`crate::Profile::ripple_focus`] takes precedence over that body.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_bodies(&self, tick: u64, follow: Option<u32>, bodies: Vec<BodyPressure>) {
        self.post_loads(tick, follow, bodies, &[]);
    }

    /// Post all reactions together, mixing rounded loads and rectangular
    /// waterplanes. IDs and limits are shared. The first valid load wins.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_loads(
        &self,
        tick: u64,
        follow: Option<u32>,
        bodies: Vec<BodyPressure>,
        planes: &[Waterplane],
    ) {
        self.post_hulls(
            tick,
            follow,
            bodies,
            planes.iter().map(|&plane| (plane, plane.force)),
        );
    }

    /// Like [Self::post_loads], with a separate hydrostatic reference in
    /// newtons for each waterplane. A freely floating hull can use its weight
    /// as the reference while reporting the actual vertical reaction in
    /// [Waterplane::force]. This keeps its own displaced volume out of the
    /// queried wave height without feeding changes in damping straight back
    /// into buoyancy. A zero reference returns the entire surface depression.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_hulls(
        &self,
        tick: u64,
        follow: Option<u32>,
        bodies: Vec<BodyPressure>,
        planes: impl IntoIterator<Item = (Waterplane, f64)>,
    ) {
        self.post_moving_hulls(
            tick,
            follow,
            bodies,
            planes.into_iter().map(|(p, load)| (p, load, [0.; 2])),
        );
    }

    /// Like [Self::post_hulls], with the world x/z velocity of each loaded
    /// waterplane in metres per second. A moving hull on the first endpoint
    /// starts with waves from its recent straight course over wet ground.
    /// Use zero velocity when starting from rest. Later displacements and
    /// changes of force always come from the posted positions and reactions.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_moving_hulls(
        &self,
        tick: u64,
        follow: Option<u32>,
        mut bodies: Vec<BodyPressure>,
        planes: impl IntoIterator<Item = (Waterplane, f64, [f64; 2])>,
    ) {
        let mut edges = BTreeMap::new();
        let valid = |body: &BodyPressure| {
            body.place.iter().all(|v| v.is_finite())
                && body.heading.is_finite()
                && body.force.is_finite()
                && body.footprint.iter().all(|v| v.is_finite() && *v > 0.0)
        };
        bodies.retain(valid);
        for (plane, reference, velocity) in planes {
            let body = BodyPressure {
                id: plane.id,
                place: plane.place,
                heading: plane.heading,
                footprint: plane.half_extent,
                force: plane.force,
            };
            if plane.spread.is_finite()
                && plane.spread > 0.0
                && (plane.force - reference).is_finite()
                && valid(&body)
                && !bodies.iter().any(|b| b.id == body.id)
            {
                edges.insert(
                    body.id,
                    Load {
                        spread: plane.spread,
                        excess: plane.force - reference,
                        velocity,
                    },
                );
                bodies.push(body);
            }
        }
        bodies.sort_by_key(|body| body.id);
        bodies.dedup_by_key(|body| body.id);
        let mut pages = self.pages.lock().expect("water interaction mailbox");
        let page = pages.bodies.entry(tick).or_default();
        page.follow = follow;
        page.refused_bodies = bodies.len().saturating_sub(self.limits.bodies as usize) as u64;
        bodies.truncate(self.limits.bodies as usize);
        page.planes = edges;
        page.bodies = bodies;
        while pages.bodies.len() > 32 {
            pages.bodies.pop_first();
        }
    }

    // The footprint is a Gaussian. 2.5 standard deviations along the
    // longer axis cover a hull at any heading. Read the newest tick
    // no later than the draw, falling back to the oldest retained page.
    #[expect(clippy::cast_possible_truncation, reason = "hull discs are GPU metres")]
    pub(super) fn clear_crests(&self, tick: u64, crests: &mut crate::crest::Crests) {
        let pages = self.pages.lock().expect("water interaction mailbox");
        if let Some((_, page)) = pages
            .bodies
            .range(..=tick)
            .next_back()
            .or_else(|| pages.bodies.first_key_value())
        {
            for body in &page.bodies {
                let radius = 2.5 * body.footprint[0].max(body.footprint[1]);
                crests.keep_clear(body.place.map(|v| v as f32), radius as f32);
            }
        }
    }

    /// Post a vertical impulse for its named tick. Pending impulses remain
    /// queued until submission reaches that tick. Retired ticks ignore late posts.
    /// Foam assumes the impulse accelerates a hemisphere of water. For
    /// a stream or a bouncing object use [`Self::post_impact`] with the
    /// energy lost by the incoming water or object.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_impulse(&self, impulse: Impulse) {
        let radius = impulse.radius.max(0.02);
        let mass = thrum_water_model::WATER_DENSITY * std::f64::consts::TAU * radius.powi(3) / 3.0;
        self.post_impact(impulse, 0.5 * impulse.vertical.powi(2) / mass);
    }

    /// Post a vertical impulse with the kinetic energy lost to the
    /// water in joules. A jet landing at normal speed `v` delivers
    /// `0.5 * mass * v * v` for the mass arriving during this tick.
    /// Only admitted downward impacts can feed foam and spray.
    /// Negative or non-finite energy rejects the whole impact.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_impact(&self, impulse: Impulse, work_j: f64) {
        if work_j.is_finite() && work_j >= 0.0 {
            self.post_kick(Kick::impact(impulse, work_j));
        }
    }

    /// Vertical entry of a sphere that entrains an air cavity. Supply the
    /// solid radius in metres, independent of the footprint over which the
    /// impulse acts. The cavity must have room to close below the surface.
    /// Use [`Self::post_impact`] for a wetting entry without an air pocket.
    /// Nonpositive or nonfinite radii and invalid work reject the entry.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_sphere_entry(&self, impulse: Impulse, work_j: f64, radius: f64) {
        self.collide(Kick::impact(impulse, work_j), Collision::Sphere(radius));
    }

    /// Post a strike with horizontal momentum transfer in world x/z
    /// (newton seconds). The wave impulse remains normal to the surface.
    /// Spray shares its launch energy between the crown and forward travel.
    /// Include the loss of horizontal kinetic energy in `work_j` once.
    /// Non-finite components and negative work reject the whole strike.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_oblique_impact(&self, impulse: Impulse, work_j: f64, horizontal: [f64; 2]) {
        self.collide(
            Kick::impact(impulse, work_j),
            Collision::Oblique(horizontal),
        );
    }

    /// Post a collision at a known instant within the named tick.
    /// `fraction` runs from 0 at the previous endpoint to 1 at this one.
    /// The waves, jet and spray take their age from that instant. Include
    /// all kinetic energy lost to water in `work_j`, in joules. Invalid
    /// fractions, negative work and non-finite contacts are ignored.
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fraction of one tick on the GPU"
    )]
    pub fn post_collision(&self, impulse: Impulse, work_j: f64, fraction: f64, kind: Collision) {
        if (0.0..=1.0).contains(&fraction) {
            let mut kick = Kick::impact(impulse, work_j);
            kick.remaining = Some((1. - fraction) as f32);
            self.collide(kick, kind);
        }
    }

    #[expect(clippy::cast_possible_truncation, reason = "the spray uses GPU metres")]
    fn collide(&self, mut kick: Kick, kind: Collision) {
        let Kick {
            impulse, work_j, ..
        } = kick;
        if !work_j.is_finite() || work_j < 0. {
            return;
        }
        match kind {
            Collision::Oblique([x, z]) if x.hypot(z).hypot(impulse.vertical).is_finite() => {
                kick.horizontal = [x, z];
            }
            Collision::Sphere(radius) if radius.is_finite() && radius > 0. => {
                if impulse.vertical > 0. && work_j > 0. {
                    // Use at most a hemisphere of the entrained mass J²/(2E).
                    // Bound the represented opening so the leading drop lands
                    // within the two-second lifetime even at the speed limit.
                    let mass = 0.5 * impulse.vertical / work_j * impulse.vertical;
                    let opening = (3. * mass
                        / (std::f64::consts::TAU * thrum_water_model::WATER_DENSITY))
                        .cbrt();
                    kick.cavity = radius.min(opening).min(impulse.radius).min(1.8) as f32;
                }
            }
            _ => return,
        }
        self.post_kick(kick);
    }

    fn post_kick(&self, kick: Kick) {
        let impulse = kick.impulse;
        if !impulse.place.iter().all(|v| v.is_finite())
            || !impulse.vertical.is_finite()
            || !impulse.radius.is_finite()
            || impulse.radius <= 0.0
        {
            return;
        }
        let mut pages = self.pages.lock().expect("water interaction mailbox");
        if pages
            .retired_through
            .is_some_and(|tick| impulse.tick <= tick)
        {
            return;
        }
        let page = pages.impulses.entry(impulse.tick).or_default();
        if page.impulse_ids.insert(impulse.id) {
            let index = page
                .impulses
                .partition_point(|entry| entry.impulse.id < impulse.id);
            page.impulses.insert(index, kick);
            if page.impulses.len() > self.limits.impulses as usize {
                page.impulses.pop();
                page.refused_impulses += 1;
            }
        }
    }
}

/// Submitted interaction state and cumulative omissions for diagnostics.
#[derive(Clone, Copy, Debug, Default)]
pub struct Report {
    /// Previous and current endpoint ticks.
    pub endpoints: Option<[u64; 2]>,
    /// Number of submitted full resets.
    pub resets: u64,
    /// Number of omitted ticks due to the catch-up bound.
    pub dropped_ticks: u64,
    /// Reactions refused by the body capacity.
    pub refused_bodies: u64,
    /// Impulses refused by the impulse capacity.
    pub refused_impulses: u64,
    /// Sources whose region did not fit the solve budget, by level.
    pub refused_regions: [u64; 2],
    /// Number of wet regions in each window at the latest step.
    pub regions: [u32; 2],
    /// Number of active depth and carriage solves in each window at the latest step.
    pub solves: [u32; 2],
    /// Nonempty regional pressure sums for near, far and fine at this step.
    pub source_sums: [u32; 3],
    /// Subsequent depth or current solves that read those same sums.
    pub source_reuses: [u32; 3],
    /// Latest carriage ladder work in the near and far windows.
    pub carriage: [CarriageReport; 2],
    /// Latest CPU time spent sampling and labelling the windows, milliseconds.
    pub labelling_ms: f64,
    /// Latest fine-level work and cumulative omissions, when the profile enables it.
    pub fine: Option<FineReport>,
}

/// Carriage reductions and the largest residual current error at a window level.
#[derive(Clone, Copy, Debug, Default)]
pub struct CarriageReport {
    /// Carriage currents omitted in regions that otherwise fit the solve budget.
    pub dropped: u32,
    /// Largest distance, in m/s, from a wet cell's current to its admitted span.
    pub maximum_error: f64,
}

/// Fine interaction work and capacity counters.
#[derive(Clone, Copy, Debug, Default)]
pub struct FineReport {
    /// Wet regions in the fine window.
    pub regions: u32,
    /// Region, depth and carriage solves across both substeps of the latest advanced frame.
    pub solves: u32,
    /// Carriage reductions across both substeps.
    pub carriage: CarriageReport,
    /// Number of spectral steps on the latest submitted tick frame, at most two.
    pub steps: u32,
    /// Cumulative ticks omitted beyond the shared eight-tick history.
    pub dropped_ticks: u64,
    /// Cumulative fine sources whose region exceeded the solve budget.
    pub refused_regions: u64,
}

/// Submitted world-space placement and packing for one interaction endpoint.
#[derive(Clone, Copy, Debug)]
pub struct Endpoint {
    /// Source tick stamped on this bank.
    pub tick: u64,
    /// World x/z of cell zero, for the near and far levels.
    pub origins: [[f32; 2]; 2],
    /// Offset in pairs of height and potential, for the near and far levels.
    pub offsets: [usize; 2],
    /// Fine-level endpoint shown at this end of the interpolation interval.
    pub fine: Option<FineEndpoint>,
}

/// Submitted world-space placement and packing for one fine endpoint.
#[derive(Clone, Copy, Debug)]
pub struct FineEndpoint {
    /// Source tick stamped on this plane.
    pub tick: u64,
    /// World x/z of its cell zero, in metres.
    pub origin: [f32; 2],
    /// Offset in pairs of height and potential.
    pub offset: usize,
}

/// Opt-in diagnostic access to the two committed endpoints.
#[derive(Clone)]
pub struct Witness {
    /// Actual near and far cell widths in metres for these banks.
    pub cell_metres: [f32; 2],
    /// Previous and current submitted banks.
    pub endpoints: [Endpoint; 2],
    /// Packed row-major `[height, potential]` pairs in GPU memory.
    pub buffer: wgpu::Buffer,
}

impl Witness {
    /// Width and height of each level in cells.
    pub const SIDE: usize = SIDE;
    /// Default metres per cell. Use [`Self::cell_metres`] for a recorded field.
    pub const CELL_METRES: [f32; 2] = [CELL_METRES[NEAR], CELL_METRES[FAR]];
    /// Metres per cell on the fine level.
    pub const FINE_CELL_METRES: f32 = CELL_METRES[FINE];
}

/// Optional witness receiver, updated only when the interaction state commits.
#[derive(Clone, Default)]
pub struct WitnessTap(pub(super) Arc<Mutex<Option<Witness>>>);

impl WitnessTap {
    /// Return the metadata and buffer of the latest submitted state.
    /// Copy it before the next frame is submitted to keep a snapshot.
    /// # Panics
    /// Panics if the witness lock was poisoned.
    pub fn latest(&self) -> Option<Witness> {
        self.0.lock().expect("interaction witness").clone()
    }
}
