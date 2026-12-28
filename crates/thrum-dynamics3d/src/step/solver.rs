//! The soft-constraint solver: contact points as rows, sub-steps, friction and bounce.
//!
//! Each sub-step advances velocities, applies the impulses each contact point held last time,
//! solves each contact as a soft constraint, advances positions and relaxes. Bounce is applied
//! at the end of the tick. Contacts are solved in the order they are given, four at a time where that
//! comes to the same (`wide.rs`).
use thrum_core::{
    profile::{Four, Number as N},
    sim::Crew,
};
use thrum_sim3d::{ContactManifold, Vector3};

use super::{SLOP, Settings, cars::Cars, joints::Joints, seams::unit, wide::Wide};
use crate::{
    Body, BodyKind, BodyState, Inertia, Turn,
    contacts::{ContactEntry, ContactKey, ContactPoint, Press},
};

/// Stiffness of a contact between two moving bodies, as a share of the sub-step rate.
///
/// The give in a contact is what damps a stack. At a quarter of the rate ten crates sway harder
/// and harder on their own, whatever the damping ratio, because one pass over the contacts a
/// sub-step leaves them behind; below a sixth a tall stack is too soft and leans over.
const CONTACT_STIFFNESS: N = N::literal(0.18);
/// Damping ratio of a contact.
const DAMPING_RATIO: N = N::literal(20.0);
/// Fastest an overlap is pushed apart, in metres a second.
pub(super) const PUSH_OUT: N = N::literal(3.0);
/// Below this speed of approach a pair does not bounce.
const RESTITUTION_THRESHOLD: N = N::ONE;
/// How far a contact point may shift on a body in one tick and still be the same point.
const SAME_POINT: N = N::literal(0.02);

/// A vector, and one number more.
#[inline]
pub(super) fn four(v: Vector3, more: N) -> Four {
    Four::new([v.x, v.y, v.z, more])
}

/// The lengths and stiffnesses every contact of one tick shares.
#[derive(Clone, Copy)]
pub(super) struct Rates {
    /// Seconds in a sub-step.
    pub(super) h: N,
    pub(super) inverse_h: N,
    /// Between two dynamic bodies.
    pub(super) moving: Soft,
    /// Against a body or level piece that is not pushed.
    pub(super) fixed: Soft,
}

impl Rates {
    pub(super) fn new(settings: &Settings) -> Self {
        let substeps = N::from_i32(i32::try_from(settings.substeps).expect("bounded substeps"));
        let h = settings.substep();
        let inverse_h = substeps / settings.tick;
        let hertz = CONTACT_STIFFNESS * inverse_h;
        Self {
            h,
            inverse_h,
            moving: Soft::new(hertz, DAMPING_RATIO, h),
            fixed: Soft::new(hertz * N::from_i32(2), DAMPING_RATIO, h),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Soft {
    pub(super) bias_rate: N,
    pub(super) mass_scale: N,
    pub(super) impulse_scale: N,
}

impl Soft {
    pub(super) fn new(hertz: N, ratio: N, h: N) -> Self {
        let omega = N::from_i32(2) * N::literal(std::f32::consts::PI) * hertz;
        let a1 = N::from_i32(2) * ratio + h * omega;
        let a2 = h * omega * a1;
        let a3 = N::ONE / (N::ONE + a2);
        Self {
            bias_rate: omega / a1,
            mass_scale: a2 * a3,
            impulse_scale: a3,
        }
    }
}

/// A body's solver state for one tick, held by rank in identity order. What contacts need of it over
/// and over lies in fours, as `wide.rs` loads it.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(super) struct Motion {
    pub(super) linear: Vector3,
    pub(super) inverse_mass: N,
    pub(super) angular: Vector3,
    beside_angular: N,
    /// How far the centre of mass has moved since the start of the tick.
    pub(super) moved: Vector3,
    beside_moved: N,
    pub(super) turn: Turn,
    pub(super) start_turn: Turn,
    /// In world axes, at the start of the tick.
    pub(super) inverse_inertia: Inertia,
    /// How fast the moving floor under it goes, for a body that its floor takes along. Damping slows
    /// it toward this.
    pub(super) floor: Vector3,
    /// Whether it stands still all tick. Its turn is then none, whichever way its body faces.
    pub(super) stands: bool,
}

impl Motion {
    /// Something that is never pushed: a level piece, or a body that does not move this tick.
    pub(super) const FIXED: Self = Self {
        linear: Vector3::ZERO,
        angular: Vector3::ZERO,
        beside_angular: N::ZERO,
        moved: Vector3::ZERO,
        beside_moved: N::ZERO,
        turn: Turn::IDENTITY,
        start_turn: Turn::IDENTITY,
        inverse_mass: N::ZERO,
        inverse_inertia: Inertia::ZERO,
        floor: Vector3::ZERO,
        stands: true,
    };

    pub(super) fn new(body: &BodyState) -> Self {
        let dynamic = body.kind() == BodyKind::Dynamic;
        Self {
            linear: body.linear,
            angular: body.angular,
            beside_angular: N::ZERO,
            moved: Vector3::ZERO,
            beside_moved: N::ZERO,
            turn: body.turn,
            start_turn: body.turn,
            inverse_mass: body.inverse_mass(),
            inverse_inertia: if dynamic {
                body.local_inverse_inertia().rotated(body.turn)
            } else {
                Inertia::ZERO
            },
            floor: Vector3::ZERO,
            stands: false,
        }
    }

    /// Its velocities, each with what lies beside it.
    #[inline]
    pub(super) fn velocities(&self) -> [Four; 2] {
        [
            four(self.linear, self.inverse_mass),
            four(self.angular, self.beside_angular),
        ]
    }

    /// Take velocities that [`Self::velocities`] gave, changed.
    #[inline]
    pub(super) fn set_velocities(&mut self, velocities: [Four; 2]) {
        let [linear, angular] = velocities.map(Four::parts);
        self.linear = Vector3::new(linear[0], linear[1], linear[2]);
        self.inverse_mass = linear[3];
        self.angular = Vector3::new(angular[0], angular[1], angular[2]);
        self.beside_angular = angular[3];
    }

    /// Where it has moved, with what lies beside that, and its turn with the axis first.
    #[inline]
    pub(super) fn pose(&self) -> [Four; 2] {
        let turn = &self.turn;
        [
            four(self.moved, self.beside_moved),
            Four::new([turn.w, turn.x, turn.y, turn.z]),
        ]
    }

    /// Go on for a sub-step at the velocities it has.
    fn advance(&mut self, h: N) {
        self.moved = self.moved + self.linear * h;
        self.turn = self.turn.advance(self.angular, h);
    }

    /// Where the motion has taken a body's origin, and its turn.
    pub(super) fn place(&self, body: &BodyState) -> (Vector3, Turn) {
        let centre = body.centre() + self.moved;
        (centre - self.turn.rotate(body.local_centre()), self.turn)
    }

    /// Resist turning by this much more in this tick, whichever way.
    pub(super) fn brace(&mut self, more: N) {
        if more <= N::ZERO {
            return;
        }
        let Some(inertia) = self.inverse_inertia.inverse() else {
            // Nothing turns it.
            return;
        };
        let braced = inertia.combined(Inertia::principal(more, more, more));
        if let Some(inverse) = braced.inverse() {
            self.inverse_inertia = inverse;
        }
    }

    /// The same body where it is, with no velocity.
    pub(super) fn at_rest(self) -> Self {
        Self {
            linear: Vector3::ZERO,
            angular: Vector3::ZERO,
            ..self
        }
    }

    /// Brace it in the middle of its turn. It keeps its spin's momentum and turns more slowly, or
    /// the bracing would give it energy that it never had.
    pub(super) fn brace_spinning(&mut self, more: N) {
        let Some(inertia) = self.inverse_inertia.inverse() else {
            return;
        };
        self.brace(more);
        self.angular = self.inverse_inertia.apply(inertia.apply(self.angular));
    }

    /// Whether so much more to resist would at least double how much it resists turning.
    pub(super) fn outruns(&self, more: N) -> bool {
        let gives = &self.inverse_inertia;
        more * (gives.xx + gives.yy + gives.zz) > N::ONE
    }

    pub(super) fn is_pushed(&self) -> bool {
        self.inverse_mass > N::ZERO
    }

    pub(super) fn point_velocity(&self, anchor: Vector3) -> Vector3 {
        self.linear + self.angular.cross(anchor)
    }
}

/// One direction along which two bodies push each other at a point, or about which they turn.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Row {
    axis: Vector3,
    /// Turning arm of a unit push on each side, and the spin that push gives.
    arms: [Vector3; 2],
    spins: [Vector3; 2],
    mass: N,
}

impl Row {
    pub(super) fn new(sides: [&Motion; 2], anchors: [Vector3; 2], axis: Vector3) -> Self {
        Self::with_arms(sides, axis, anchors.map(|anchor| anchor.cross(axis)))
    }

    /// A row that turns the pair about an axis and does not push it anywhere.
    pub(super) fn about(sides: [&Motion; 2], axis: Vector3) -> Self {
        Self::with_arms(sides, Vector3::ZERO, [axis; 2])
    }

    fn with_arms([a, b]: [&Motion; 2], axis: Vector3, arms: [Vector3; 2]) -> Self {
        let spins = [
            a.inverse_inertia.apply(arms[0]),
            b.inverse_inertia.apply(arms[1]),
        ];
        let give = a.inverse_mass + b.inverse_mass + spins[0].dot(arms[0]) + spins[1].dot(arms[1]);
        Self {
            axis,
            arms,
            spins,
            mass: if give > N::ZERO {
                N::ONE / give
            } else {
                N::ZERO
            },
        }
    }

    pub(super) fn from_parts(
        axis: Vector3,
        arms: [Vector3; 2],
        spins: [Vector3; 2],
        mass: N,
    ) -> Self {
        Self {
            axis,
            arms,
            spins,
            mass,
        }
    }

    /// The same row the other way round.
    pub(super) fn flipped(mut self) -> Self {
        self.axis = -self.axis;
        self.arms = self.arms.map(|arm| -arm);
        self.spins = self.spins.map(|spin| -spin);
        self
    }

    pub(super) fn turns(&self) -> bool {
        self.axis == Vector3::ZERO
    }

    pub(super) fn axis(&self) -> Vector3 {
        self.axis
    }

    /// The turning arm of a unit push on the second body.
    pub(super) fn arm(&self) -> Vector3 {
        self.arms[1]
    }

    pub(super) fn mass(&self) -> N {
        self.mass
    }

    /// The speed along this row, at its side `own`, that a unit push of another row at its side
    /// `other` gives a body.
    pub(super) fn gives(&self, by: &Self, own: usize, other: usize, body: &Motion) -> N {
        self.axis.dot(by.axis) * body.inverse_mass + self.arms[own].dot(by.spins[other])
    }

    /// Speed at which the pair parts along the axis.
    pub(super) fn speed(&self, motions: &[Motion], (a, b): (usize, usize)) -> N {
        let (a, b) = (&motions[a], &motions[b]);
        self.axis.dot(b.linear - a.linear) + self.arms[1].dot(b.angular)
            - self.arms[0].dot(a.angular)
    }

    pub(super) fn push(&self, motions: &mut [Motion], (a, b): (usize, usize), impulse: N) {
        let a = &mut motions[a];
        if a.is_pushed() {
            a.linear = a.linear - self.axis * (impulse * a.inverse_mass);
            a.angular = a.angular - self.spins[0] * impulse;
        }
        let b = &mut motions[b];
        if b.is_pushed() {
            b.linear = b.linear + self.axis * (impulse * b.inverse_mass);
            b.angular = b.angular + self.spins[1] * impulse;
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Point {
    pub(super) position: Vector3,
    /// The contact point from each side's centre of mass.
    arms: [Vector3; 2],
    /// The same in that side's own axes.
    local_anchors: [Vector3; 2],
    base_separation: N,
    pub(super) separation: N,
    pub(super) normal_impulse: N,
    pub(super) tangent_impulse: [N; 2],
    pub(super) relative_velocity: N,
    lift: N,
    pub(super) total_impulse: N,
    pub(super) feature: u32,
}

impl Point {
    /// Whether the point pressed this tick, or started it within a resting contact's overlap.
    pub(super) fn touches(&self) -> bool {
        self.total_impulse > N::ZERO || self.separation <= SLOP
    }

    /// The two arms, the two anchors, and beside them the separation where both bodies stood and
    /// what the point pushes with along the normal and the two tangents.
    #[inline]
    pub(super) fn fours(&self) -> [Four; 4] {
        [
            four(self.arms[0], self.base_separation),
            four(self.arms[1], self.normal_impulse),
            four(self.local_anchors[0], self.tangent_impulse[0]),
            four(self.local_anchors[1], self.tangent_impulse[1]),
        ]
    }

    fn current_separation(&self, a: &Motion, b: &Motion, normal: Vector3) -> N {
        let along = a.turn.rotate(self.local_anchors[0]);
        let across = b.turn.rotate(self.local_anchors[1]);
        ((b.moved - a.moved) + (across - along)).dot(normal) + self.base_separation
    }
}

/// What a contact is made from, `a` before `b`.
pub(super) struct ContactInput {
    pub(super) key: ContactKey,
    pub(super) ranks: (usize, usize),
    pub(super) centres: (Vector3, Vector3),
    /// The acceleration each side falls under.
    pub(super) falls: (Vector3, Vector3),
    /// How far each side's surface is rounded out from its core, along the normal.
    pub(super) skins: (N, N),
    pub(super) manifold: ContactManifold,
    pub(super) friction: N,
    pub(super) restitution: N,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Constraint {
    pub(super) key: ContactKey,
    pub(super) ranks: (usize, usize),
    pub(super) normal: Vector3,
    pub(super) friction: N,
    restitution: N,
    /// What to add to the speed at which side `b` slides over `a`, along each tangent, for a moving
    /// floor that has yet to give a part of its speed to the body on it.
    pub(super) held_back: [N; 2],
    /// Whether no point carried an impulse in, as when two bodies have just met.
    pub(super) fresh: bool,
    /// The side whose axes the points are remembered in.
    held: usize,
    count: usize,
    points: [Point; 4],
}

pub(super) fn tangents(normal: Vector3) -> [Vector3; 2] {
    let pick = if normal.x.abs() < N::literal(0.9) {
        Vector3::AXES[0]
    } else {
        Vector3::AXES[1]
    };
    let first = unit(normal.cross(pick)).unwrap_or(Vector3::AXES[1]);
    [first, unit(normal.cross(first)).unwrap_or(Vector3::AXES[2])]
}

impl Constraint {
    pub(super) fn new(input: &ContactInput, motions: &[Motion], rates: &Rates) -> Self {
        let sides = [&motions[input.ranks.0], &motions[input.ranks.1]];
        let normal = input.manifold.normal;
        let pull = (input.falls.0 - input.falls.1).dot(normal);
        let mut points = [Point::default(); 4];
        for (slot, found) in points.iter_mut().zip(input.manifold.points()) {
            let anchors = [found.point - input.centres.0, found.point - input.centres.1];
            // A ball or capsule rolls over its contact, so only the core under the rounded
            // surface turns with it. Turning the surface point too would lift it off mid-tick.
            let cores = [
                anchors[0] - normal * input.skins.0,
                anchors[1] + normal * input.skins.1,
            ];
            let approach = normal
                .dot(sides[1].point_velocity(anchors[1]) - sides[0].point_velocity(anchors[0]));
            *slot = Point {
                position: found.point,
                arms: anchors,
                local_anchors: [
                    sides[0].start_turn.unrotate(cores[0]),
                    sides[1].start_turn.unrotate(cores[1]),
                ],
                base_separation: found.separation - (cores[1] - cores[0]).dot(normal),
                separation: found.separation,
                feature: found.feature,
                // The speed the pair will meet at: the speed of approach at the start of the
                // tick, quickened by gravity across the gap. Bounce keeps this speed, so a ball
                // that is stopped at the surface mid-tick loses none of its fall.
                relative_velocity: if approach < N::ZERO
                    && pull > N::ZERO
                    && found.separation > N::ZERO
                {
                    -(approach * approach + N::from_i32(2) * pull * found.separation).sqrt()
                } else {
                    approach
                },
                // A sub-step advances velocity before position, so a body leaving the surface
                // loses one sub-step of the pull before it moves. A bounce gives it back.
                lift: pull.max(N::ZERO) * rates.h,
                ..Point::default()
            };
        }
        Self {
            key: input.key,
            ranks: input.ranks,
            normal,
            friction: input.friction,
            restitution: input.restitution,
            held_back: [N::ZERO; 2],
            fresh: true,
            held: usize::from(!sides[0].is_pushed()),
            count: input.manifold.points().len(),
            points,
        }
    }

    pub(super) fn points(&self) -> &[Point] {
        &self.points[..self.count]
    }

    pub(super) fn points_mut(&mut self) -> &mut [Point] {
        &mut self.points[..self.count]
    }

    /// Where the two pressed each other over a tick this long.
    pub(super) fn pressed<'a>(
        &'a self,
        motions: &[Motion],
        tick: N,
    ) -> impl Iterator<Item = Press> + use<'a> {
        let (a, partner) = self.key.partner();
        let normal = self.normal;
        let moved = motions[[self.ranks.0, self.ranks.1][self.held]].moved;
        let pressed = self.points().iter();
        let pressed = pressed.filter(|point| point.total_impulse > N::ZERO);
        pressed.map(move |point| Press {
            a,
            partner,
            point: point.position + moved,
            normal,
            load: point.total_impulse / tick,
        })
    }

    /// The contact as the next tick starts from it.
    pub(super) fn kept(&self) -> ContactEntry {
        let mut points = [ContactPoint::default(); 4];
        for (slot, point) in points.iter_mut().zip(self.points()) {
            *slot = ContactPoint {
                feature: point.feature,
                anchor: point.local_anchors[self.held],
                normal_impulse: point.normal_impulse,
                tangent_impulse: point.tangent_impulse,
            };
        }
        ContactEntry {
            key: self.key,
            touching: self.points().iter().any(Point::touches),
            solved_impulse: self
                .points()
                .iter()
                .fold(N::ZERO, |sum, point| sum + point.total_impulse),
            count: u8::try_from(self.count).expect("four points"),
            points,
        }
    }

    /// Start each point from the impulses the same point ended the last tick with: the one with
    /// its features, or else the nearest that no other point has.
    ///
    /// Where two equal faces meet, the least turn swaps which one's corners the points are named
    /// after. A stack that lost its impulses each time would never come to rest.
    pub(super) fn carry(&mut self, kept: &[ContactPoint]) {
        let mut taken = [false; 4];
        let mut found = [None; 4];
        for (found, point) in found.iter_mut().zip(self.points()) {
            *found = kept.iter().position(|was| was.feature == point.feature);
            if let Some(at) = *found {
                taken[at] = true;
            }
        }
        for (at, found) in found.iter_mut().enumerate().take(self.count) {
            if found.is_none() {
                let anchor = self.points[at].local_anchors[self.held];
                let mut nearest = SAME_POINT;
                for (at, was) in kept.iter().enumerate().filter(|&(at, _)| !taken[at]) {
                    let apart = (was.anchor - anchor).length();
                    if apart < nearest {
                        nearest = apart;
                        *found = Some(at);
                    }
                }
                if let Some(at) = *found {
                    taken[at] = true;
                }
            }
        }
        for (point, found) in self.points_mut().iter_mut().zip(found) {
            if let Some(at) = found {
                point.normal_impulse = kept[at].normal_impulse;
                point.tangent_impulse = kept[at].tangent_impulse;
            }
        }
        self.fresh = self.points().iter().all(|p| p.normal_impulse == N::ZERO);
    }

    /// Deepest overlap of the contact where its bodies are now, or zero.
    pub(super) fn overlap(&self, motions: &[Motion]) -> N {
        let (a, b) = (&motions[self.ranks.0], &motions[self.ranks.1]);
        self.points().iter().fold(N::ZERO, |deepest, point| {
            deepest.max(-point.current_separation(a, b, self.normal))
        })
    }

    pub(super) fn friction(&self) -> N {
        self.friction
    }

    /// Let the floor under this body rub on it as if it went slower by so much.
    pub(super) fn hold_back(&mut self, rank: usize, by: Vector3) {
        if by != Vector3::ZERO {
            let by = if self.ranks.0 == rank { -by } else { by };
            self.held_back = tangents(self.normal).map(|axis| axis.dot(by));
        }
    }

    /// The middle of its points, and how hard they press for a sub-step.
    pub(super) fn bears(&self) -> (Vector3, N) {
        let mut middle = Vector3::ZERO;
        let mut load = N::ZERO;
        for point in self.points() {
            middle = middle + point.position;
            load = load + point.normal_impulse;
        }
        let count = i32::try_from(self.count.max(1)).expect("four points");
        (middle / N::from_i32(count), load)
    }

    /// Whether its bodies pressed each other in the tick.
    pub(super) fn pushed(&self) -> bool {
        let mut points = self.points().iter();
        points.any(|point| point.total_impulse > N::ZERO)
    }

    /// The ranks of its two bodies.
    pub(super) fn ranks(&self) -> (usize, usize) {
        self.ranks
    }

    /// How far from the centre of mass of each body, by rank, a point presses it.
    pub(super) fn arms(&self, point: usize) -> [(usize, N); 2] {
        let [a, b] = self.points[point].local_anchors.map(Vector3::length);
        [(self.ranks.0, a), (self.ranks.1, b)]
    }

    /// Give back the speed that the pair met with, or a part. `solved` gives the most that a point
    /// pushed in one go, and its row along the normal.
    pub(super) fn bounce(&mut self, motions: &mut [Motion], solved: impl Fn(usize) -> (N, Row)) {
        if self.restitution == N::ZERO {
            return;
        }
        let mut given = [N::ZERO; 4];
        for pass in 0..4 {
            for at in 0..self.count {
                let at = if pass % 2 == 1 {
                    self.count - 1 - at
                } else {
                    at
                };
                let point = &mut self.points[at];
                let (most, row) = solved(at);
                if point.relative_velocity > -RESTITUTION_THRESHOLD || most == N::ZERO {
                    continue;
                }
                let speed = row.speed(motions, self.ranks);
                let change =
                    -(row.mass * (speed + self.restitution * point.relative_velocity - point.lift));
                let total = (given[at] + change).max(N::ZERO);
                let applied = total - given[at];
                given[at] = total;
                row.push(motions, self.ranks, applied);
                point.total_impulse = point.total_impulse + applied;
            }
        }
    }
}

impl BodyState {
    /// Where a tick takes a body that nothing pushes, at the velocities it has. A kinematic body
    /// ends a step here to the bit.
    pub fn coasted(&self, settings: &Settings) -> (Vector3, Turn) {
        let mut motion = Motion::new(self);
        let h = settings.substep();
        for _ in 0..settings.substeps {
            motion.advance(h);
        }
        motion.place(self)
    }
}

/// Advance `movers`, each a body and its rank in `motions`, through one tick.
pub(super) fn solve<'a>(
    crew: &Crew,
    settings: &Settings,
    rates: &Rates,
    movers: &(impl Iterator<Item = (usize, &'a Body)> + Clone),
    motions: &mut [Motion],
    (constraints, wide): (&mut [Constraint], &mut Wide),
    joints: &mut Joints,
    cars: &mut Cars,
) {
    let h = rates.h;
    for substep in 0..settings.substeps {
        let reverse = substep % 2 == 1;
        for (rank, body) in movers.clone() {
            if body.kind() == BodyKind::Dynamic {
                advance_velocity(&mut motions[rank], body, settings.gravity, h);
            }
        }
        if substep == 0 {
            joints.brace(motions, rates, constraints);
            wide.fill(crew, constraints, motions, rates);
        }
        joints.start(motions, rates, settings.tick, substep == 0);
        wide.warm_start(crew, motions);
        cars.solve(motions, rates);
        wide.solve(crew, motions, rates, true, reverse);
        // Joints come after the contacts, or crates on a hinged platform never come to rest.
        joints.solve(motions, rates, (constraints, wide), true);
        for (rank, _) in movers.clone() {
            motions[rank].advance(h);
        }
        wide.solve(crew, motions, rates, false, reverse);
        joints.solve(motions, rates, (constraints, wide), false);
        joints.add_up(rates);
    }
    wide.finish(crew, constraints, motions);
}

fn advance_velocity(motion: &mut Motion, body: &Body, gravity: Vector3, h: N) {
    let (force, torque) = body.applied();
    if body.linear_damping > N::ZERO {
        let slows = N::ONE + h * body.linear_damping;
        motion.linear = if motion.floor == Vector3::ZERO {
            motion.linear / slows
        } else {
            (motion.linear - motion.floor) / slows + motion.floor
        };
    }
    let push = force * motion.inverse_mass + gravity * body.gravity_scale;
    motion.linear = motion.linear + push * h;
    if body.angular_damping > N::ZERO {
        motion.angular = motion.angular / (N::ONE + h * body.angular_damping);
    }
    if torque != Vector3::ZERO {
        // The torque is in world axes and the body turns under it during the tick.
        let spin = motion.turn.rotate(
            body.local_inverse_inertia()
                .apply(motion.turn.unrotate(torque)),
        );
        motion.angular = motion.angular + spin * h;
    }
}
