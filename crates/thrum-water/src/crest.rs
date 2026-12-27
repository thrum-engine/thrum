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
    /// Wind wave number, hull bounds about the anchor in YZ, spray exposure in W.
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

    pub(super) fn from_live(
        sample: &crate::live_waves::Sample,
        anchor: [f32; 2],
        seconds: f64,
    ) -> Self {
        Self::new(
            &sample.long,
            sample.wind,
            anchor,
            seconds,
            sample.rms,
            sample.choppiness,
        )
    }

    pub(super) fn clear_hulls(
        &mut self,
        time: thrum_render::contribution::EffectTime,
        interaction: Option<&crate::interaction::Mailbox>,
        query: Option<&crate::query::QueryMailbox>,
    ) {
        if self.active() {
            if let Some(mailbox) = interaction {
                mailbox.clear_crests(time.tick, self);
            } else if let Some(mailbox) = query {
                mailbox.clear_crests(time, self);
            }
        }
    }

    /// Keep a packed list of the sixteen nearest discs. Both pressure
    /// loads and passive buoyancy samples use this small shader record.
    pub(super) fn keep_clear(&mut self, place: [f32; 2], radius: f32) {
        if radius <= 0. || !radius.is_finite() || !place.iter().all(|v| v.is_finite()) {
            return;
        }
        let [x, z, ..] = self.anchor_gain;
        let distance = |p: [f32; 2]| (p[0] - x).powi(2) + (p[1] - z).powi(2);
        let reach = distance(place);
        let Some(at) = self
            .hulls
            .iter()
            .position(|h| h[2] == 0. || distance([h[0], h[1]]) > reach)
        else {
            return;
        };
        // The W lane of the first disc stores pixel scale, independently
        // of how many hulls are present.
        let pixel = self.hulls[0][3];
        if self.hulls[at][2] > 0. {
            self.hulls.copy_within(at..HULLS - 1, at + 1);
        }
        // The extra extent of an evicted disc is conservative. Rebuilt on
        // each frame, this lets most vertices skip the entire hull list.
        self.group[1] = self.group[1].max((place[0] - x).abs() + radius);
        self.group[2] = self.group[2].max((place[1] - z).abs() + radius);
        self.hulls[at] = [place[0], place[1], radius, 0.];
        self.hulls[0][3] = pixel;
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
    fn only_the_nearest_hulls_are_packed_and_all_are_inside_the_early_out() {
        use bytemuck::Zeroable;
        let mut shape = Crests::zeroed();
        shape.anchor_gain = [120., -3., 1., 1.];
        shape.set_spray_exposure(0.01, 1080);
        let radius = shape.hulls[0][3];
        shape.keep_clear([120., -3.], 0.);
        shape.keep_clear([120., f32::NAN], 4.);
        for dx in (1_i16..=21).rev() {
            shape.keep_clear([120. + f32::from(dx), -5.], 2.5);
        }
        assert_eq!(shape.hulls[0][3], radius);
        for ([x, z, r, _], dx) in shape.hulls.into_iter().zip(1_i16..) {
            assert_eq!(x, 120. + f32::from(dx));
            assert_eq!([z, r], [-5., 2.5]);
            assert!((x - 120.).abs() + r <= shape.group[1]);
            assert!((z + 3.).abs() + r <= shape.group[2]);
        }
    }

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
