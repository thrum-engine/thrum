//! One period of the solved run-up, sampled in the incident wave's frame.
use super::super::{agitation, mesh::STEPS};
use std::f64::consts::TAU;
use thrum_sea_model::Component;

pub(super) const PHASES: usize = STEPS / 2;
pub(super) const MAX_CELLS: usize = 16_384;

/// Periodic flow in a shallow strip, with a dry landward boundary.
/// Prepared once from the same bed and incoming wave as the breaker.
#[derive(Clone)]
pub struct Runup {
    pub(super) start: f64,
    pub(super) join: f64,
    pub(super) spacing: [f64; 2],
    pub(super) size: [usize; 2],
    pub(super) delays: Vec<f64>,
    pub(super) values: Vec<[f32; 4]>,
    pub(super) turns: Vec<f32>,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "nonnegative coordinates within the prepared grid"
)]
pub(super) fn index(x: f64) -> usize {
    x as usize
}

impl Runup {
    /// Start along the transect, overlap length and both spacings, in metres.
    pub fn grid(&self) -> [f64; 4] {
        [self.start, self.join, self.spacing[0], self.spacing[1]]
    }

    /// Shoreward columns, alongshore rows and phases per incident period.
    pub fn size(&self) -> [usize; 3] {
        [self.size[0], self.size[1], PHASES]
    }

    /// Phase-major rows. Signed liquid thickness at the centre, velocity
    /// along and across the transect and energy release per density and
    /// plan area per second. Samples fall at the end of each interval.
    pub fn samples(&self) -> &[[f32; 4]] {
        &self.values
    }

    /// Signed shoreward offset of the free boundary above each centre,
    /// in metres, with the same phase order as [Self::samples].
    pub fn surface_offsets(&self) -> &[f32] {
        &self.turns
    }

    /// Additional arrival time in incident periods at each alongshore
    /// row. The shallow solution already includes these delays.
    pub fn arrival_delays(&self) -> &[f64] {
        &self.delays
    }

    pub(in super::super) fn delay(&self, side: f64) -> f64 {
        let last = self.delays.len() - 1;
        let row = (side / self.spacing[1] + 0.5 * last as f64).clamp(0., last as f64);
        let i = index(row).min(last - 1);
        self.delays[i] + (row - i as f64) * (self.delays[i + 1] - self.delays[i])
    }

    pub(crate) fn coordinates(
        &self,
        (origin, [a, b]): ([f64; 2], [f64; 2]),
        p: [f64; 2],
    ) -> ([f64; 2], f64) {
        let [x, z] = [p[0] - origin[0], p[1] - origin[1]];
        let along = x * a + z * b - self.start;
        let side = z * a - x * b;
        let h = 0.5 * (self.size[1] - 1) as f64;
        let uv = [along / self.spacing[0], side / self.spacing[1] + h];
        let smooth = |v: f64| {
            let v = v.clamp(0., 1.);
            v * v * (3. - 2. * v)
        };
        let end = (self.size[0] - 1) as f64 - uv[0];
        let weight =
            smooth(along / self.join) * smooth(0.5 * end) * smooth(0.5 * (h - (uv[1] - h).abs()));
        (uv, weight)
    }

    pub(crate) fn sample<const VERTICAL: bool>(
        &self,
        inlet: [f64; 2],
        uv: [f64; 2],
        time: f64,
        wave: Component,
    ) -> ([f64; 4], f64) {
        let phase = (-wave.anchored_phase(inlet, time) / TAU).rem_euclid(1.);
        let at = phase * PHASES as f64;
        let [nx, ny] = self.size;
        let [x, y] = uv;
        let j = index(x).min(nx - 2) + index(y).min(ny - 2) * nx;
        let read = |k: usize| {
            let row = |i: usize| {
                let get = |q: usize| {
                    let ix = (i % PHASES) * nx * ny + j + q;
                    f64::from(if k == 4 {
                        self.turns[ix]
                    } else {
                        self.values[ix][k]
                    })
                };
                let line = |v: usize| get(v) + x.fract() * (get(v + 1) - get(v));
                line(0) + y.fract() * (line(nx) - line(0))
            };
            let t = index(at);
            let a = row(t + PHASES - 1);
            a + at.fract() * (row(t) - a)
        };
        let turn = read(4);
        if !VERTICAL {
            return ([0.; 4], turn);
        }
        let mut value: [f64; 4] = std::array::from_fn(read);
        let station = x * self.spacing[0];
        let l = (y - 0.5 * (ny - 1) as f64) * self.spacing[1];
        value[0] += agitation::runup(value[0], value[3], station, l, phase, wave);
        (value, turn)
    }
}
