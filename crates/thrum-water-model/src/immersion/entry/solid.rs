//! Free translation of a small solid using a local moving plane. The same
//! shell supplies contact support, dynamic pressure, buoyancy and wetting.
use super::{
    Crossing, EntryEnd, EntryLoad, EntryPoint, Flux, GRAVITY, Surface, Vector, WaterEntry,
    WaterError, along, offset,
};
use std::sync::Arc;
mod ellipsoid;

#[derive(Clone, Copy, Debug)]
struct Key {
    point: EntryPoint,
    wet: f64,
}

/// A solid in free translation under gravity and water pressure. Orientation
/// is fixed. Intended for small objects which see one flow and one local
/// surface. For rotating or driven objects integrate [`crate::WaterLoad`]
/// instead. An optional horizontal bed arrests descent. Pressure can lift
/// the body again after contact.
#[derive(Debug)]
pub struct TranslatingSolid {
    faces: Vec<[Vector; 3]>,
    mass: f64,
    heave: super::Heave,
    radius: f64,
    reactions: Vec<EntryLoad>,
    swept: [Flux; 2],
    low: f64,
    high: f64,
    stopped: bool,
    immersed: bool,
    frame: Vec<Key>,
    entries: Vec<(f64, Arc<WaterEntry>)>,
    carried: usize,
}

fn fall(mut p: EntryPoint, dt: f64) -> EntryPoint {
    p.time += dt;
    p.centre = along(p.centre, p.velocity, dt);
    p.centre[1] -= 0.5 * GRAVITY * dt * dt;
    p.velocity[1] -= GRAVITY * dt;
    p
}

// Positive downward crossing time, including a flight that starts
// on the plane heading away from it. Avoid subtracting adjacent roots.
fn arrival(gap: f64, rise: f64) -> f64 {
    if !gap.is_finite() {
        return f64::INFINITY;
    }
    let v = (rise * rise + 2. * GRAVITY * gap.max(0.)).sqrt();
    if rise >= 0. {
        (rise + v) / GRAVITY
    } else {
        2. * gap.max(0.) / (v - rise)
    }
}

impl TranslatingSolid {
    /// Build an outward-wound, closed shell. Faces are in world axes,
    /// relative to the centre of mass. Units are metres, kg and seconds.
    ///
    /// # Errors
    /// Requires finite initial conditions, positive mass and a shell
    /// with positive vertical extent.
    pub fn new(
        faces: Vec<[[f64; 3]; 3]>,
        mass: f64,
        centre: [f64; 3],
        velocity: [f64; 3],
    ) -> Result<Self, WaterError> {
        let vertices = faces.iter().flatten();
        let finite = vertices
            .clone()
            .flatten()
            .copied()
            .chain(centre)
            .chain(velocity)
            .chain([mass])
            .all(f64::is_finite);
        let low = vertices.clone().map(|x| x[1]).fold(f64::INFINITY, f64::min);
        let high = vertices.map(|x| x[1]).fold(f64::NEG_INFINITY, f64::max);
        if !finite || mass <= 0. || high <= low || !(high - low).is_normal() {
            return Err(WaterError::new(
                "solid",
                "invalid shell or initial conditions",
            ));
        }
        let point = EntryPoint {
            time: 0.,
            centre,
            velocity,
        };
        let heave = super::Heave::for_shell(&faces, mass, low, high);
        let area: f64 = faces
            .iter()
            .map(|&[a, b, c]| 0.5 * super::cross(offset(b, a), offset(c, a))[1].max(0.))
            .sum();
        let radius = (area / std::f64::consts::PI).sqrt();
        if !radius.is_normal() {
            return Err(WaterError::new("solid", "expected positive projected area"));
        }
        Ok(Self {
            faces,
            mass,
            heave,
            radius,
            reactions: Vec::new(),
            swept: [Flux::default(); 2],
            low,
            high,
            stopped: false,
            immersed: false,
            frame: vec![Key { point, wet: low }],
            entries: Vec::new(),
            carried: 0,
        })
    }

    fn last(&self) -> Key {
        *self.frame.last().expect("initial position")
    }

    /// Can the submerged volume support the body in still water?
    #[must_use]
    pub fn can_float(&self) -> bool {
        self.heave.area > 0.
    }

    /// The bed supports the body at the end of the last step. Keep
    /// sampling if the solid can refloat or the bed or flow can change.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// Radius of a circle with this shell's projected horizontal area.
    #[must_use]
    pub fn radius(&self) -> f64 {
        self.radius
    }

    /// Volume swept by the continuing motion in this step. Fast entries
    /// already available through [`Self::entries`] are excluded.
    pub fn displacements(&self) -> impl Iterator<Item = crate::SweptVolume> {
        Flux::parts(self.swept, 1., self.last().point.time)
    }

    /// Continuing surface reactions during the last step. These intervals
    /// exclude brief entries already reported by [`Self::entries`] and
    /// pressure deep enough to act entirely below the free surface.
    #[must_use]
    pub fn surface_loads(&self) -> &[EntryLoad] {
        &self.reactions
    }

    /// New contacts expressed as fractions of the last step, for use
    /// with the interaction mailbox. A crossing spanning several steps is
    /// returned only once, on the step that made first contact.
    pub fn entries(&self) -> impl Iterator<Item = (f64, Arc<WaterEntry>)> + '_ {
        let dt = self.last().point.time;
        self.entries[self.carried..]
            .iter()
            .map(move |(t, entry)| ((t / dt).clamp(0., 1.), Arc::clone(entry)))
    }

    /// Position and velocity at a fraction of the last step. The time
    /// field is in seconds since the start of the step.
    #[must_use]
    pub fn at(&self, fraction: f64) -> EntryPoint {
        self.key(fraction).point
    }

    /// Highest wet level so far relative to the centre in metres. Uses
    /// the local surface height and a horizontal mark on the solid.
    #[must_use]
    pub fn wet_height(&self, fraction: f64) -> f64 {
        self.key(fraction).wet
    }

    fn key(&self, fraction: f64) -> Key {
        let t = self.last().point.time * fraction.clamp(0., 1.);
        let i = self.frame.partition_point(|k| k.point.time <= t);
        let Some(&next) = self.frame.get(i) else {
            return self.last();
        };
        if i == 0 {
            return self.frame[0];
        }
        let prev = self.frame[i - 1];
        let dt = t - prev.point.time;
        let f = dt / (next.point.time - prev.point.time);
        let a = prev.point.velocity;
        let velocity = along(a, offset(next.point.velocity, a), f);
        let centre = along(prev.point.centre, along(a, velocity, 1.), 0.5 * dt);
        Key {
            point: EntryPoint {
                time: t,
                centre,
                velocity,
            },
            wet: prev.wet + (next.wet - prev.wet) * f,
        }
    }

    /// Integrate one step of `dt` seconds. Supply the water at the end
    /// of the step, at world x/z `at` near the body. The optional bed is
    /// its elevation in metres. Only the incident flow acts during a
    /// short entry. Subsequent motion uses fresh surface answers.
    ///
    /// # Errors
    /// Rejects invalid clocks and samples or an unresolved pressure step.
    pub fn advance(
        &mut self,
        dt: f64,
        at: [f64; 2],
        water: &Surface,
        bed: Option<f64>,
    ) -> Result<(), WaterError> {
        let sample = water.sample;
        let finite = at
            .into_iter()
            .chain(sample.velocity)
            .chain(sample.slope)
            .chain([sample.height, sample.height_dt])
            .chain(bed)
            .all(f64::is_finite);
        if !dt.is_normal() || dt <= 0. || !finite {
            return Err(WaterError::new(
                "solid",
                "invalid time, bed or water answer",
            ));
        }
        let mut start = self.last();
        let elapsed = start.point.time;
        start.point.time = 0.;
        let mut water = *water;
        water.sample.height -= water.sample.height_dt * dt;
        let [sx, sz] = sample.slope;
        let mut bottom = f64::INFINITY;
        let mut top = f64::NEG_INFINITY;
        for &[x, y, z] in self.faces.iter().flatten() {
            let h = y - sx * x - sz * z;
            bottom = bottom.min(h);
            top = top.max(h);
        }
        self.reactions.clear();
        self.swept = [Flux::default(); 2];
        let scene = Crossing {
            faces: &self.faces,
            water,
            mass: self.mass,
            heave: self.heave,
            first: EntryPoint {
                centre: [at[0], 0., at[1]],
                ..start.point
            },
        };
        let mut step = Step {
            scene,
            dt,
            span: self.high - self.low,
            floor: bed.map_or(f64::NEG_INFINITY, |y| y - self.low),
            high: self.high,
            state: start,
            frame: &mut self.frame,
            top,
            reactions: &mut self.reactions,
            swept: &mut self.swept,
        };
        step.frame.clear();
        step.frame.push(start);
        self.entries.retain_mut(|(at, entry)| {
            *at -= elapsed;
            *at + entry.last().time > 0.
        });
        self.carried = self.entries.len();
        if let Some((at, entry)) = self.entries.last() {
            step.follow(*at, entry);
        }
        self.stopped = false;
        for _ in 0..512 {
            if step.state.point.centre[1] <= step.floor && step.grounded() {
                self.stopped = true;
                return Ok(());
            }
            let from = step.state.point;
            if from.time >= dt {
                return Ok(());
            }
            let gap = bottom - step.scene.height(from);
            let rise =
                from.velocity[1] - sx * from.velocity[0] - sz * from.velocity[2] - sample.height_dt;
            if !water.wet || gap > 1e-9 {
                self.immersed = false;
            }
            if water.wet && gap < -1e-9 {
                self.immersed = true;
            }
            if self.immersed {
                step.wet()?;
                continue;
            }
            let remaining = dt - from.time;
            let arrival_water = if water.wet {
                arrival(gap, rise)
            } else {
                f64::INFINITY
            };
            let arrival_bed = arrival(from.centre[1] - step.floor, from.velocity[1]);
            let until = remaining.min(arrival_water).min(arrival_bed);
            let mut end = fall(from, until);
            if until >= remaining {
                end.time = dt;
            }
            if arrival_bed <= until {
                end.centre[1] = step.floor;
            }
            if until > 0. {
                step.push(end, false);
            }
            if arrival_bed <= until || arrival_water > remaining + 1e-11 {
                continue;
            }
            if rise - GRAVITY * until >= 0. {
                self.immersed = true;
                continue;
            }
            let entry = step.enter()?;
            self.immersed = entry.end() != EntryEnd::Clear;
            self.entries.push((end.time, Arc::new(entry)));
        }
        Err(WaterError::new(
            "solid",
            "too many pressure steps in one tick",
        ))
    }
}

struct Step<'a> {
    scene: Crossing<'a>,
    dt: f64,
    span: f64,
    floor: f64,
    high: f64,
    state: Key,
    frame: &'a mut Vec<Key>,
    top: f64,
    reactions: &'a mut Vec<EntryLoad>,
    swept: &'a mut [Flux; 2],
}

impl Step<'_> {
    fn push(&mut self, point: EntryPoint, wet: bool) {
        self.state.point = point;
        if wet {
            self.state.wet = self.state.wet.max(self.scene.height(point).min(self.high));
        }
        self.frame.push(self.state);
    }

    // Inelastic contact with a rough, horizontal bed. Its reaction
    // can push up but cannot pull down. A rising surface can unload the
    // bed partway through this tick. Preserve that instant in the replay.
    fn grounded(&mut self) -> bool {
        let mut rest = self.state.point;
        rest.centre[1] = self.floor;
        if rest.velocity[1] > 0. {
            self.push(rest, self.scene.water.wet);
            return false;
        }
        rest.velocity = [0.; 3];
        let wet = self.scene.water.wet;
        self.push(rest, wet);
        let lifted = |t| {
            wet && self.scene.load(EntryPoint { time: t, ..rest }).force[1]
                > self.scene.mass * GRAVITY * (1. + 1.0e-10)
        };
        if lifted(rest.time) {
            return false;
        }
        if self.scene.water.sample.height_dt > 0. && lifted(self.dt) {
            let (mut lo, mut hi) = (rest.time, self.dt);
            for _ in 0..28 {
                let t = lo.midpoint(hi);
                if lifted(t) {
                    hi = t;
                } else {
                    lo = t;
                }
            }
            rest.time = hi;
            self.push(rest, wet);
            return false;
        }
        rest.time = self.dt;
        self.push(rest, wet);
        true
    }

    fn follow(&mut self, start: f64, entry: &WaterEntry) {
        let last = entry.last();
        let finish = (start + last.time).min(self.dt);
        let cursor = self.state.point.time;
        for &(mut point, _) in &entry.points {
            point.time += start;
            if point.time >= finish {
                break;
            }
            if point.time > cursor {
                self.push(point, true);
            }
        }
        let mut end = if finish >= start + last.time {
            last
        } else {
            entry.at(finish - start)
        };
        end.time = finish;
        self.push(end, true);
    }

    fn enter(&mut self) -> Result<WaterEntry, WaterError> {
        let point = self.state.point;
        let [x, y, z] = point.centre;
        let mut incident = self.scene.water;
        incident.sample.height = y + self.scene.height(point);
        if self.floor.is_finite() {
            incident.depth = incident.sample.height - (self.floor + self.high - self.span);
        }
        let path = WaterEntry::solve(
            self.scene.faces,
            [x, z],
            point.velocity,
            self.scene.mass,
            &incident,
            Some((y, self.floor)),
        )?;
        self.follow(point.time, &path);
        Ok(path)
    }

    fn wet(&mut self) -> Result<(), WaterError> {
        let from = self.state.point;
        let load = self.scene.load(from);
        let base = (self.dt - from.time).min((self.span / GRAVITY).sqrt() / 8.);
        let (step, (mut end, mut reaction, mut flow)) =
            self.scene.bounded(from, base, self.span, &load)?;
        if end.centre[1] <= self.floor {
            let mut low = 0.0;
            let mut high = step;
            for _ in 0..28 {
                let t = f64::midpoint(low, high);
                let (next, impulse, trial) = self.scene.advance(from, t, &load);
                if next.centre[1] <= self.floor {
                    high = t;
                    end = next;
                    reaction = impulse;
                    flow = trial;
                } else {
                    low = t;
                }
            }
            end.centre[1] = self.floor;
        }
        let dt = end.time - from.time;
        let centre = along(from.centre, from.velocity, 0.5 * dt);
        for (total, rate) in self.swept.iter_mut().zip(flow) {
            total.integrate(rate, centre, reaction.time, dt);
        }
        if self.scene.height(from).midpoint(self.scene.height(end)) < self.top {
            self.reactions.push(reaction);
        }
        self.push(end, true);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
