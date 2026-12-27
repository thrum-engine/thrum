//! The brief free-surface crossing of a translating solid. Close the local
//! problem once, on the incident tangent plane, before its own waves arrive.
use super::{BodyMotion, Flux, Vector, WaterLoad, along, cross, dot, offset};
use crate::{GRAVITY, Surface, WaterError};
use std::f64::consts::PI;
mod heave;
use heave::Heave;
mod hull;
pub use hull::WaterHull;
mod solid;
pub use solid::TranslatingSolid;

/// What ended a free-surface crossing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EntryEnd {
    /// All of the shell has emerged.
    Clear,
    /// All of the shell is underwater.
    Submerged,
    /// Contact persists. Resume ordinary loading with fresh water answers.
    Wet,
}

/// A position and velocity during a resolved water entry.
#[derive(Clone, Copy, Debug)]
pub struct EntryPoint {
    /// Seconds since the first wet point.
    pub time: f64,
    /// Centre of mass in world metres.
    pub centre: [f64; 3],
    /// World velocity in metres per second.
    pub velocity: [f64; 3],
}

/// Pressure over one part of a crossing.
#[derive(Clone, Copy, Debug)]
pub struct EntryLoad {
    /// Seconds after first contact at the middle of this interval.
    pub time: f64,
    /// Pressure centre in world x/z metres.
    pub place: [f64; 2],
    /// Horizontal footprint covariance xx, xz, zz, in square metres.
    pub spread: [f64; 3],
    /// Impulse on the solid, in newton seconds. Water takes its opposite.
    pub impulse: [f64; 3],
    /// Relative mechanical energy dissipated in this interval, in joules.
    pub loss: f64,
}

/// A short, fixed-attitude contact. The game owns flight outside the
/// crossing, orientation and solid collisions. A tumbling body should
/// instead integrate [`WaterLoad`] on its changing faces at each substep.
#[derive(Debug)]
pub struct WaterEntry {
    end: EntryEnd,
    first: EntryPoint,
    radius: f64,
    normal_speed: f64,
    aperture: f64,
    points: Vec<(EntryPoint, EntryLoad)>,
}

struct Crossing<'a> {
    faces: &'a [[Vector; 3]],
    water: Surface,
    mass: f64,
    first: EntryPoint,
    heave: Heave,
}

type Trial = (EntryPoint, EntryLoad, [Flux; 2]);

impl Crossing<'_> {
    // Surface height in the translating body's frame. Use the actual
    // Eulerian rate and the motion across the slope exactly once.
    fn height(&self, point: EntryPoint) -> f64 {
        let water = self.water.sample;
        let [x, _, z] = offset(point.centre, self.first.centre);
        water.height - point.centre[1]
            + water.slope[0] * x
            + water.slope[1] * z
            + water.height_dt * point.time
    }

    fn load(&self, point: EntryPoint) -> WaterLoad {
        let mut water = self.water;
        water.sample.height = self.height(point);
        let motion = BodyMotion {
            velocity: point.velocity,
            ..BodyMotion::default()
        };
        let mut load = WaterLoad::default();
        for &face in self.faces {
            load.add_face(motion, face, [0.; 2], &water);
        }
        self.heave.react(
            &mut load,
            self.mass,
            point.velocity[1] - water.sample.velocity[1],
        );
        load
    }

    fn bounded(
        &self,
        from: EntryPoint,
        base: f64,
        span: f64,
        load: &WaterLoad,
    ) -> Result<(f64, Trial), WaterError> {
        // A broad face on a light object can shed its momentum in
        // much less than a shell crossing. Bound each kick, including
        // the predictor, by the incident speed before accepting it.
        let flow = offset(from.velocity, self.water.sample.velocity);
        let budget = 0.01 * (dot(flow, flow) + 0.001 * GRAVITY * span);
        // Track the entire fluid impulse during the short entry. Only
        // the subsequent heave solver has a resting waterplane. There
        // the weight already supported does not accelerate the solid.
        let mut force = load.force;
        if self.heave.area > 0. && load.waterplane > 0. {
            force[1] -= self.mass * GRAVITY;
        }
        let mut step = base;
        let mut next;
        loop {
            next = self.advance(from, step, load);
            let kick = offset(next.0.velocity, from.velocity);
            let predictor = dot(force, force) * (step / self.mass).powi(2);
            if dot(kick, kick) <= budget && predictor <= budget && next.1.loss.is_finite() {
                return Ok((step, next));
            }
            step *= 0.5;
            if !step.is_normal() || step <= base * 1e-8 {
                return Err(WaterError::new(
                    "entry",
                    "pressure exceeds the resolved entry range",
                ));
            }
        }
    }

    fn advance(&self, start: EntryPoint, step: f64, prior: &WaterLoad) -> Trial {
        let move_by = |dt: f64, load: &WaterLoad| {
            let mut velocity = along(start.velocity, load.force, dt / self.mass);
            velocity[1] -= GRAVITY * dt;
            let centre = along(start.centre, along(velocity, start.velocity, 1.), 0.5 * dt);
            EntryPoint {
                time: start.time + dt,
                centre,
                velocity,
            }
        };
        let middle = move_by(0.5 * step, prior);
        let load = self.load(middle);
        let [x, _, z] = along(middle.centre, load.vertical.mean, 1.);
        let end = move_by(step, &load);
        // Work of the impulse uses the actual mean relative velocity.
        // Using the predictor here would also spend the kinetic energy
        // the object has already given up within this interval.
        let relative = offset(
            along(start.velocity, offset(end.velocity, start.velocity), 0.5),
            self.water.sample.velocity,
        );
        let work = -dot(load.dynamic, relative) * step;
        (
            end,
            EntryLoad {
                time: middle.time,
                place: [x, z],
                spread: load.vertical.covariance(),
                impulse: load.force.map(|v| step * v),
                loss: work.max(0.),
            },
            load.flow,
        )
    }
}

impl WaterEntry {
    /// Resolve a short entry from first touch, with gravity and pressure.
    /// Faces are a closed, outward-wound shell, in world axes relative to
    /// the centre of mass. `place` is the centre's x/z location in metres.
    /// Supply the incident water at that point, mass in kg and velocity
    /// in m/s. The lowest support point determines the initial height.
    ///
    /// The liquid is locally planar for this one crossing. Use smaller
    /// independent patches for bodies extending across different flows.
    /// A persistent contact returns [`EntryEnd::Wet`] within 96 steps.
    ///
    /// # Errors
    /// Requires a wet sample, positive mass, finite inputs, a shell of
    /// positive thickness and motion into the water.
    pub fn from_touch(
        faces: &[[[f64; 3]; 3]],
        place: [f64; 2],
        velocity: [f64; 3],
        mass: f64,
        water: &Surface,
    ) -> Result<Self, WaterError> {
        Self::solve(faces, place, velocity, mass, water, None)
    }

    fn solve(
        faces: &[[Vector; 3]],
        place: [f64; 2],
        velocity: Vector,
        mass: f64,
        water: &Surface,
        limits: Option<(f64, f64)>,
    ) -> Result<Self, WaterError> {
        let sample = water.sample;
        let [sx, sz] = sample.slope;
        let inward = |v: Vector| sample.height_dt + sx * v[0] + sz * v[2] - v[1];
        let speed = inward(velocity);
        let finite = place
            .into_iter()
            .chain(velocity)
            .chain(sample.velocity)
            .chain([mass, speed, sample.height, sx, sz])
            .all(f64::is_finite);
        if !(water.wet && speed > 0. && mass > 0. && finite) {
            return Err(WaterError::new(
                "entry",
                "expected finite incoming motion at a wet surface",
            ));
        }
        let mut bottom = f64::INFINITY;
        let mut top = f64::NEG_INFINITY;
        for &[x, y, z] in faces.iter().flatten() {
            let h = y - sx * x - sz * z;
            if !h.is_finite() {
                return Err(WaterError::new("entry", "expected finite face vertices"));
            }
            bottom = bottom.min(h);
            top = top.max(h);
        }
        let span = top - bottom;
        if !span.is_normal() || span <= 0. {
            return Err(WaterError::new(
                "entry",
                "expected a shell of positive thickness",
            ));
        }
        let normal = [-sx, 1., -sz];
        let length = dot(normal, normal).sqrt();
        // Area of the front projected onto the incident tangent plane.
        // On a concave shell this counts exposed faces without a visibility solve.
        let area: f64 = faces
            .iter()
            .map(|&[a, b, c]| 0.5 * dot(cross(offset(b, a), offset(c, a)), normal).max(0.) / length)
            .sum();
        let radius = (area / PI).sqrt();
        if !radius.is_normal() {
            return Err(WaterError::new("entry", "expected positive projected area"));
        }
        let (height, floor) = limits.unwrap_or((sample.height - bottom, f64::NEG_INFINITY));
        let first = EntryPoint {
            time: 0.,
            centre: [place[0], height, place[1]],
            velocity,
        };
        let scene = Crossing {
            faces,
            water: *water,
            mass,
            first,
            heave: Heave::default(),
        };
        let mut entry = Self {
            first,
            radius,
            normal_speed: speed / length,
            aperture: 0.,
            end: EntryEnd::Wet,
            points: Vec::with_capacity(32),
        };
        // Resolve both the time to cross the shell and the time gravity
        // needs to change the immersion by a shell height. The game tick
        // does not change the answer.
        let base = (span / speed).min((span / GRAVITY).sqrt()) / 16.;
        if !base.is_normal() || !first.centre[1].is_finite() {
            return Err(WaterError::new("entry", "unrepresentable surface crossing"));
        }
        let mut rising = false;
        for _ in 0..96 {
            let from = entry.last();
            let load = scene.load(from);
            let (step, mut next) = scene.bounded(from, base, span, &load)?;
            let depth = scene.height(next.0);
            let exit = depth <= bottom;
            let submerged = depth >= top;
            if exit || submerged || next.0.centre[1] <= floor {
                let mut low = 0.0_f64;
                let mut high = step;
                for _ in 0..28 {
                    let t = low.midpoint(high);
                    let probe = scene.advance(from, t, &load);
                    let h = scene.height(probe.0);
                    if (exit && h <= bottom)
                        || (submerged && h >= top)
                        || probe.0.centre[1] <= floor
                    {
                        next = probe;
                        high = t;
                    } else {
                        low = t;
                    }
                }
                entry.end = if next.0.centre[1] <= floor {
                    EntryEnd::Wet
                } else if exit {
                    EntryEnd::Clear
                } else {
                    EntryEnd::Submerged
                };
                entry.points.push((next.0, next.1));
                break;
            }
            entry.points.push((next.0, next.1));
            // The first recovery failed to clear the surface. Return
            // control before a long glide can outrun this tangent plane.
            let receding = inward(next.0.velocity) < 0.;
            if rising && !receding {
                break;
            }
            rising = receding;
        }
        if entry.end == EntryEnd::Submerged && water.depth >= span.max(2. * radius) {
            // A central collapse needs the opening to remain over the body.
            // Relative travel through the tangent plane erodes its width.
            let last = entry.last();
            let shift = along(
                offset(last.centre, first.centre),
                sample.velocity,
                -last.time,
            );
            let across = along(shift, normal, -dot(shift, normal) / dot(normal, normal));
            entry.aperture = (radius - dot(across, across).sqrt()).max(0.);
        }
        Ok(entry)
    }

    /// Radius of a circle covering the same projected area, in metres.
    #[must_use]
    pub fn radius(&self) -> f64 {
        self.radius
    }

    /// Approximate radius available for a central air cavity in metres.
    /// The advancing contact angle is measured through water, in radians.
    /// Zero for a glancing pass or insufficient clearance under the surface.
    /// The threshold is based on smooth spheres in room-temperature water.
    /// Its extension to other shapes and the transition width are estimates.
    #[must_use]
    pub fn cavity_radius(&self, contact_angle: f64) -> f64 {
        if !(0.0..=PI).contains(&contact_angle) {
            return 0.;
        }
        // Duez et al., arXiv:cond-mat/0701093, eqs. 1–2.
        // Capillary velocity = surface tension / dynamic viscosity.
        let capillary = crate::CAPILLARY_COEFFICIENT / 1.0e-6;
        let threshold = capillary * (7. / (9. * 15. * 2.) * (PI - contact_angle).powi(3)).min(0.1);
        let wet = (0.5 + (self.normal_speed - threshold) / (0.3 * self.normal_speed)).clamp(0., 1.);
        self.aperture * wet * wet * (3. - 2. * wet)
    }

    /// The endpoint and its time since first touch.
    #[must_use]
    pub fn last(&self) -> EntryPoint {
        self.points.last().map_or(self.first, |p| p.0)
    }

    /// What the body meets next.
    #[must_use]
    pub fn end(&self) -> EntryEnd {
        self.end
    }

    /// Force history, integrated over disjoint steps.
    pub fn loads(&self) -> impl ExactSizeIterator<Item = EntryLoad> + '_ {
        self.points.iter().map(|p| p.1)
    }

    /// Centre and velocity at elapsed seconds, clamped to this crossing.
    #[must_use]
    pub fn at(&self, time: f64) -> EntryPoint {
        let i = self.points.partition_point(|p| p.0.time <= time);
        let Some(&(to, _)) = self.points.get(i) else {
            return self.last();
        };
        let from = if i > 0 {
            self.points[i - 1].0
        } else {
            self.first
        };
        let dt = (time - from.time).max(0.);
        let velocity = along(
            from.velocity,
            offset(to.velocity, from.velocity),
            dt / (to.time - from.time),
        );
        EntryPoint {
            centre: along(from.centre, along(from.velocity, velocity, 1.), 0.5 * dt),
            velocity,
            time: from.time + dt,
        }
    }
}
#[cfg(test)]
mod tests;
