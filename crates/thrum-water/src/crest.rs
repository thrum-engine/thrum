use bytemuck::{Pod, Zeroable};
use thrum_sea_model::Component;

const DIRS: usize = 8;
/// Floating bodies that keep the render-only crown lift off their hulls.
pub(super) const HULLS: usize = 16;
const TARGET_WAVELENGTH: f64 = 44.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Crests {
    modes: [[f32; 4]; DIRS],
    anchor_gain: [f32; 4],
    crown: [f32; 4],
    /// Wave number of the wind band in X and spray exposure in seconds in W.
    group: [f32; 4],
    /// XYZ lanes keep the crown clear of each hull. Slot zero's W
    /// carries the minimum spray radius in clip space for this view.
    hulls: [[f32; 4]; HULLS],
}

impl Crests {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "bounded shutter speed and physical render height"
    )]
    pub(super) fn set_spray_exposure(&mut self, interval: f64, height: u32) {
        self.hulls[0][3] = 1.4 / height.max(1) as f32;
        self.group[3] = interval.min(1. / 30.) as f32;
    }

    pub(super) fn active(self) -> bool {
        self.anchor_gain[3] > 0.0
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "bounded crest records use GPU metres and angles"
    )]
    pub(super) fn new(
        long: &[Component],
        wind: [f32; 2],
        anchor: [f32; 2],
        seconds: f64,
        height_rms: f32,
        choppiness: f64,
    ) -> Self {
        let [x, z] = wind.map(f64::from);
        let speed = x.hypot(z);
        if speed <= 8.0 {
            return Self::zeroed();
        }
        let ridge_k = std::f64::consts::TAU / TARGET_WAVELENGTH;
        let length = |wave: &Component| wave.wave_vector[0].hypot(wave.wave_vector[1]);
        let (bands, _) = long.as_chunks::<DIRS>();
        let Some(band) = bands.iter().min_by(|a, b| {
            let error = |band: &[Component; DIRS]| (length(&band[0]) / ridge_k).ln().abs();
            error(a).total_cmp(&error(b))
        }) else {
            return Self::zeroed();
        };
        let t = ((speed - 8.0) / 10.0).min(1.0);
        let strength = t * t * (3.0 - 2.0 * t);
        let mut contraction = 0.0;
        let modes = std::array::from_fn(|index| {
            let wave = band[index];
            let [kx, kz] = wave.wave_vector;
            let k = length(&wave);
            let direction = (kx.mul_add(x, kz * z) / (k * speed)).max(0.0);
            let amplitude = strength * wave.amplitude * direction * direction;
            contraction += amplitude * k;
            [
                kx as f32,
                kz as f32,
                wave.anchored_phase(anchor.map(f64::from), seconds) as f32,
                (amplitude / k) as f32,
            ]
        });
        if contraction == 0.0 {
            return Self::zeroed();
        }
        let gain = (0.56 / contraction).min(7.0);
        let (added_variance, cross_term) =
            band.iter()
                .zip(modes)
                .fold((0.0, 0.0), |sum, (wave, mode)| {
                    let k = length(wave);
                    let compression = gain * k * k * f64::from(mode[3]);
                    let field = choppiness * k * wave.amplitude;
                    (
                        sum.0 + 0.5 * compression * compression,
                        sum.1 + field * compression,
                    )
                });
        Self {
            modes,
            group: [ridge_k as f32, 0.0, 0.0, 0.0],
            anchor_gain: [anchor[0], anchor[1], gain as f32, strength as f32],
            crown: [
                height_rms.max(0.001),
                2.0 * height_rms.max(0.001),
                added_variance as f32,
                cross_term as f32,
            ],
            hulls: [[0.0; 4]; HULLS],
        }
    }

    /// Name the hulls whose surroundings the drawn crown lift keeps clear, nearest the
    /// crest anchor first. The lift is drawn only: the query does not see it, so a hull
    /// left inside a lifted crest would read as sunk in it.
    #[expect(clippy::cast_possible_truncation, reason = "hull discs are GPU metres")]
    pub(super) fn keep_clear(&mut self, bodies: &[crate::interaction::BodyPressure]) {
        self.hulls = [[0.0; 4]; HULLS];
        if !self.active() {
            return;
        }
        let anchor = [
            f64::from(self.anchor_gain[0]),
            f64::from(self.anchor_gain[1]),
        ];
        let reach = |body: &crate::interaction::BodyPressure| {
            (body.place[0] - anchor[0]).hypot(body.place[1] - anchor[1])
        };
        let mut nearest: Vec<_> = bodies.iter().collect();
        nearest.sort_by(|a, b| reach(a).total_cmp(&reach(b)));
        for (slot, body) in self.hulls.iter_mut().zip(nearest) {
            // The footprint is a Gaussian of the hull's pressure; 2.5 standard
            // deviations along its longer axis covers the hull at any heading.
            let radius = 2.5 * body.footprint[0].max(body.footprint[1]);
            *slot = [
                body.place[0] as f32,
                body.place[1] as f32,
                radius as f32,
                0.0,
            ];
        }
    }

    pub(super) fn expand_bounds(self, displacement: [f32; 2]) -> [f32; 2] {
        if self.anchor_gain[3] == 0.0 {
            return displacement;
        }
        let amplitude: f32 = self.modes.iter().map(|m| m[3] * m[0].hypot(m[1])).sum();
        [
            (displacement[0] + amplitude * self.anchor_gain[2]).next_up(),
            (displacement[1] + self.crown[1]).next_up(),
        ]
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::Crests;

    #[test]
    fn the_wind_band_moves_with_the_waves_and_cannot_fold_or_raise_a_spike() {
        let sea = thrum_sea_model::Spectrum::build(&thrum_sea_model::Forcing {
            wind_speed: 19.,
            wind_direction: 0.,
            fetch: 100_000.,
            swells: Vec::new(),
        })
        .expect("wind sea");
        let shape = |wind, time| Crests::new(&sea.long, [wind, 0.], [142., 32.], time, 1.15, 1.);
        assert!(!shape(8., 0.).active());
        let a = shape(19., 0.);
        let b = shape(19., 1.);
        assert!(a.active());
        let mut contraction = 0.;
        let mut moving = false;
        for (now, after) in a.modes.iter().zip(b.modes) {
            let [x, z, phase, scale] = *now;
            let k = x.hypot(z);
            assert!((35. ..=55.).contains(&(std::f32::consts::TAU / k)));
            if x <= 0. {
                assert_eq!(scale, 0.);
            }
            contraction += a.anchor_gain[2] * k * k * scale;
            moving |= scale > 0. && (phase.cos() - after[2].cos()).abs() > 0.05;
        }
        assert!(moving);
        assert!(contraction > 0. && contraction <= 0.560_001);
        let bounds = a.expand_bounds([0., 0.]);
        assert!(bounds[0] > 0.);
        assert!((2.3..=2.300_001).contains(&bounds[1]));
    }

    pub(crate) fn record_layout() -> thrum_test_support::records::RecordLayout {
        thrum_test_support::record!(Crests as "CrestField", modes, anchor_gain, crown, group, hulls)
    }
}
