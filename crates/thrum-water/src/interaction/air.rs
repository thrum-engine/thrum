//! Short lived air carried below an impact. Gas is part of the foam
//! work budget. Its position follows the contact clock, including on
//! draws between simulation steps and after a missed presentation.
#[cfg(test)]
mod tests;

use super::Kick;
use bytemuck::{Pod, Zeroable};
use std::f64::consts::TAU;
use thrum_render::contribution::EffectTime;
use thrum_water_model::{CAPILLARY_COEFFICIENT, GRAVITY, Map, WATER_DENSITY};

const LIMIT: usize = 16;
const BUBBLE_RADIUS: f64 = 0.00125;
// The film represents the depth integral of this same gas from
// above. The wet lens resolves the portion trapped in the initial wake.
const WORK_SHARE: f64 = 0.065;
pub(crate) const STRIDE: usize = size_of::<Plume>();
// Two sides of the pinch, then 48 clusters with 16 resolved bubbles each.
pub(crate) const VERTICES: u32 = 6 * (20 * 24 + 48 * 17);

fn rise_speed() -> f64 {
    (GRAVITY * BUBBLE_RADIUS + CAPILLARY_COEFFICIENT / BUBBLE_RADIUS).sqrt()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Plume {
    centre: [f32; 4],
    radii: [f32; 4],
    drift: [f32; 4],
    shape: [f32; 4],
    trail: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Plumes([Plume; LIMIT]);

/// Splash includes surface skims and unresolved strikes. When the
/// solver knows the body passed through with no ventilation, it can
/// rule out a deep cloud without suppressing spray or surface waves.
#[derive(Clone, Copy)]
pub(super) enum Intake {
    Splash,
    Wetted,
    Pocket(Descent),
}

/// Continue the body's downward motion only until the neck closes.
/// In the short interval after leaving the entry solver use quadratic
/// drag, with the loss per metre inferred from the solved crossing.
#[derive(Clone, Copy)]
pub(super) struct Descent {
    level: f64,
    velocity: [f64; 3],
    drag: f64,
}

impl Descent {
    pub(super) fn new(entry: &thrum_water_model::WaterEntry, t: f64) -> Self {
        let first = entry.at(0.);
        let last = entry.last();
        let now = entry.at(t);
        let travel = first.centre[1] - last.centre[1];
        let ratio = first.velocity[1] / last.velocity[1].min(-0.001);
        let drag = ratio.max(1.).ln() / travel.max(0.001);
        Self {
            level: now.centre[1],
            velocity: now.velocity,
            drag,
        }
    }

    fn elapsed(self, t: f64) -> f64 {
        // u' = -k u² integrates to log(1+k u0 t)/k metres.
        let rate = self.drag * (-self.velocity[1]).max(0.);
        if rate <= 1e-6 {
            t
        } else {
            (rate * t).ln_1p() / rate
        }
    }

    fn depth(self, t: f64, surface: f64) -> f64 {
        surface - self.level - self.elapsed(t) * self.velocity[1]
    }
}

#[derive(Clone, Copy)]
struct Release {
    tick: u64,
    remaining: f64,
    start: [f64; 2],
    current: [f64; 2],
    body: usize,
    phase: f64,
    radius: f64,
    speed: f64,
    depth: f64,
    volume: f64,
    cavity: f64,
    axis: [f64; 2],
    extent: [f64; 2],
    sweep: [f64; 2],
    plunge: Option<Descent>,
    seal: f64,
}

impl Release {
    fn new(hit: &Kick, map: &Map) -> Option<Self> {
        let plunge = match hit.air {
            Intake::Wetted => return None,
            Intake::Splash => None,
            Intake::Pocket(path) => Some(path),
        };
        let path = hit.spray_path();
        let column = map.sample(path.place)?;
        let impulse = hit.impulse;
        let radius = impulse.radius.max(0.02);
        // Same affected mass and speed as the ejecta. Only the normal
        // component can carry gas down. A very oblique strike instead
        // lays it out along the portion of the contact already traversed.
        let [u, v] = hit.horizontal;
        let j = hit.spray_vertical.hypot(u.hypot(v));
        let speed = hit.launch_speed(j) * (hit.spray_vertical / j);
        let cavity = f64::from(hit.cavity);
        let seal = hit.seal_time();
        let depth = plunge
            .map_or_else(
                || (speed * speed / (2. * GRAVITY)).min(4. * radius),
                |path| path.depth(seal, column.row.level),
            )
            .min(column.depth - 0.60 * cavity);
        if depth <= 0.002 || !depth.is_finite() || !(speed > 0. && speed.is_finite()) {
            return None;
        }
        let [dx, dz, span, _] = path.travel.map(f64::from);
        let length = dx.hypot(dz);
        let axis = if length > 0. {
            [dx / length, dz / length]
        } else {
            [1., 0.]
        };
        let extent = if span < 0. {
            [length, -span]
        } else {
            [radius; 2]
        };
        let sweep = if span > 0. { [length, span] } else { [0.; 2] };
        let phase = u16::try_from((impulse.tick.wrapping_mul(40503) ^ impulse.id) & 65535).ok()?;
        // Never charge less than the mean lift of the transported stock.
        // Nor can submergence trap more air than the swept column holds.
        let head = (2.4 * rise_speed()).max(depth);
        let available = WORK_SHARE * hit.work_j / (WATER_DENSITY * GRAVITY * head);
        let area = if plunge.is_some() {
            cavity * cavity
        } else {
            extent[0] * extent[1]
        };
        let volume = available.min(0.5 * TAU * area * depth);
        if volume <= 0. || !volume.is_finite() {
            return None;
        }
        Some(Self {
            tick: impulse.tick,
            remaining: f64::from(path.remaining.unwrap_or_default()),
            start: path.place,
            current: column.row.current,
            body: column.body,
            phase: f64::from(phase) / 65536.,
            radius,
            speed,
            depth,
            volume,
            cavity,
            plunge,
            seal,
            axis,
            extent,
            sweep,
        })
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "only short relative ages are visible"
    )]
    fn age(&self, time: EffectTime) -> f64 {
        (time.tick.saturating_sub(self.tick) as f64 + f64::from(time.alpha) - 1. + self.remaining)
            * time.tick_duration.as_secs_f64()
    }

    fn rise(&self, age: f64) -> f64 {
        // Pinch-off is also the start of the returning jet. A splash
        // contact stops carrying gas down at the end of its plunge.
        let end = if self.seal > 0. {
            self.seal
        } else {
            (self.depth / self.speed).max(self.sweep[1])
        };
        (age - end).max(0.) * rise_speed()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "metres, gas volume and normalized times in display precision"
    )]
    fn sample(&self, time: EffectTime, map: &Map) -> Option<Plume> {
        let age = self.age(time);
        let rise = self.rise(age);
        if age <= 0. || rise >= self.depth {
            return None;
        }
        let [travel, duration] = self.sweep;
        let swept = (age / duration.max(1e-6)).min(1.);
        let reach = travel * swept;
        let at = std::array::from_fn(|i| {
            self.start[i] + 0.5 * reach * self.axis[i] + age * self.current[i]
        });
        let column = map.sample(at)?;
        let level = column.row.level;
        let depth = self.depth.min(column.depth);
        if column.body != self.body || depth <= rise {
            return None;
        }
        let mut fall = self.speed * age;
        let mut lean = [0.; 2];
        if let Some(path) = self.plunge {
            let time = age.min(self.seal);
            fall = path.depth(time, level);
            lean = [0, 2].map(|i| (path.velocity[i] - self.current[i / 2]) * path.elapsed(time));
        }
        let length = fall.clamp(0., depth);
        if length < 0.001 {
            return None;
        }
        let scale = (self.radius / GRAVITY).sqrt();
        let [x, z] = at;
        let [a, c] = self.extent;
        let volume = self.volume * swept * length / depth;
        Some(Plume {
            centre: [x, level + rise, z, volume].map(|v| v as f32),
            radii: [a + 0.5 * reach, length, c, age].map(|v| v as f32),
            drift: [
                self.axis[0],
                self.axis[1],
                self.phase,
                (age - self.seal) / scale,
            ]
            .map(|v| v as f32),
            shape: [self.radius, level, rise, self.cavity].map(|v| v as f32),
            trail: [lean[0], lean[1], self.seal, self.depth].map(|v| v as f32),
        })
    }
}

#[derive(Default)]
pub(super) struct Suspension {
    accepted: Vec<Release>,
    pending: Vec<Release>,
}

impl Suspension {
    pub(super) fn record(&mut self, map: &Map, time: EffectTime, reset: bool, hits: &[Kick]) {
        self.pending.clear();
        let arrivals = hits.iter().rev().filter_map(|hit| Release::new(hit, map));
        let old = self.accepted.iter().filter(|_| !reset).copied();
        self.pending.extend(
            arrivals
                .chain(old)
                .filter(|p| p.rise(p.age(time)) < p.depth)
                .take(LIMIT),
        );
    }

    pub(super) fn submit(&mut self) {
        std::mem::swap(&mut self.accepted, &mut self.pending);
    }

    fn source(&self, recorded: bool) -> &[Release] {
        if recorded {
            &self.pending
        } else {
            &self.accepted
        }
    }

    pub(super) fn empty(&self, recorded: bool) -> bool {
        self.source(recorded).is_empty()
    }

    pub(super) fn sample(
        &self,
        map: &Map,
        time: EffectTime,
        recorded: bool,
        out: &mut Plumes,
    ) -> usize {
        let source = self.source(recorded);
        let mut count = 0;
        for p in source.iter().filter_map(|p| p.sample(time, map)) {
            out.0[count] = p;
            count += 1;
        }
        count
    }
}
