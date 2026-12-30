//! The incident wave and its relative arrival along the measured transect.
//! A projected cut and a full sample must transport the same crest.
use super::swash::smooth;
use crate::{BreakerRun, Row};
use thrum_sea_model::Component;

pub(super) struct Incident<'a> {
    run: &'a BreakerRun,
    wave: &'a Component,
    modes: [[f64; 4]; 4],
    time: f64,
}

impl<'a> Incident<'a> {
    pub(super) fn new(run: &'a BreakerRun, waves: &'a [Component], time: f64) -> Option<Self> {
        let (wave, modes) = run.incident_wave(waves, time)?;
        Some(Self {
            run,
            wave,
            modes,
            time,
        })
    }

    pub(super) fn axis(&self) -> [f64; 2] {
        self.run.transect().1
    }

    // The prepared section fixes the centre clock. Move the rest of the
    // front by the change relative to that transect, just as for refraction.
    fn arrival(&self, p: [f64; 2], time: f64) -> Component {
        let mut wave = *self.wave;
        if self.modes[0][3] == 0. {
            return wave;
        }
        let ([x, z], [a, b]) = self.run.transect();
        let side = a * (p[1] - z) - b * (p[0] - x);
        for [k, w, phase, gain] in self.modes {
            let at = phase - w * (time - self.time);
            wave.phase += gain * ((at + k * side).sin() - at.sin());
        }
        wave
    }

    pub(super) fn sample<const VERTICAL: bool>(
        &self,
        rest: [f64; 2],
        time: f64,
        row: Row,
        depth: f64,
        survey: f64,
    ) -> ([f64; 4], f64, f64) {
        let run = self.run;
        if survey == 0.0 || (row.level - run.incident().1).abs() >= 0.0001 {
            return ([0.; 4], 0., 0.);
        }
        let wave = self.arrival(rest, time);
        let gain = survey * row.gains[0].clamp(0., 1.);
        let (q, weight) = if depth > 0. {
            let (q, w) = run.sample::<VERTICAL>(rest, time, wave);
            (q, w * gain * smooth(depth / run.grid().1))
        } else {
            ([0.; 4], 0.)
        };
        let Some(strip) = run.runup() else {
            return (q, weight, 0.);
        };
        let (uv, blend) = strip.coordinates(run.transect(), rest);
        let wet = blend * gain;
        if wet == 0. {
            return (q, weight, 0.);
        }
        let total = weight * (1. - wet) + wet;
        let part = wet / total;
        // A rolling face can return over the same column. The
        // projected cut and the full sample use the identical offset.
        let ([h, u, v, _], turn) = strip.sample::<VERTICAL>(run.inlet(), uv, time, wave);
        let target = [turn, h - depth, u, 0.];
        (
            std::array::from_fn(|i| q[i] + part * (target[i] - q[i])),
            total,
            v * part,
        )
    }
}
