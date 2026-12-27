//! Free jets from round and rectangular openings. The volume is
//! already booked by the caller. A section only redistributes it.
use crate::{CAPILLARY_COEFFICIENT, WaterError};
use std::f64::consts::PI;

/// Angular samples per jet section. Four samples resolve each turn
/// of the highest geometric mode. Smaller scales go to the optics.
pub const JET_SIDES: usize = 24;

// The first harmonic translates the jet. The higher ones deform it.
const N: usize = 6;
// The angular basis is shared by the tap, round drain and slotted ports.
// Only dimensionless numbers are cached. No phase is advanced here.
struct Modes {
    harmonic: [[f64; 2]; N],
    basis: [[[f64; 2]; N]; JET_SIDES],
}

static MODES: std::sync::LazyLock<Modes> = std::sync::LazyLock::new(|| {
    let mut harmonic = std::array::from_fn(|i| {
        let m = (i + 1) as f64;
        let k = (m * (m + 1.)).sqrt();
        [m.powf(-5. / 6.), if i % 2 == 0 { k } else { -k }]
    });
    let optical = 1.5 * (N as f64 + 0.5).powf(-2. / 3.);
    let norm = optical + harmonic.iter().map(|v| v[0] * v[0]).sum::<f64>();
    for v in &mut harmonic {
        v[0] *= (2. / norm).sqrt();
    }
    let basis = std::array::from_fn(|j| {
        std::array::from_fn(|i| {
            let (s, c) = (2. * PI * ((i + 1) * j) as f64 / JET_SIDES as f64).sin_cos();
            [c, s]
        })
    });
    Modes { harmonic, basis }
});

/// The local state of a jet at release, in the frame of the opening.
/// The label counts units of half a hydraulic diameter (2A/P).
/// Integrate [Self::label_rate] over time and retain it with each release.
#[derive(Clone, Copy, Debug)]
pub struct JetInlet {
    flow: f64,
    width: Option<f64>,
    length: f64,
    speed: f64,
    rms: f64,
}

impl JetInlet {
    /// Use the accepted volume divided by the step and the absolute exit
    /// speed for the area in m². Supply the width in metres for a slot
    /// or `None` for a round jet. Speed is in m/s.
    ///
    /// # Errors
    /// Rejects a dry, stationary or non-finite inlet. Leave a gap
    /// between the last wet release and the next opening.
    pub fn new(area: f64, speed: f64, width: Option<f64>) -> Result<Self, WaterError> {
        let flow = area * speed;
        let radius = width.map_or_else(|| (area / PI).sqrt(), |w| area / (w + area / w));
        let length = 0.14 * radius;
        let reynolds = speed * 2. * radius / 1e-6;
        if ![speed, flow, length, reynolds, speed / radius]
            .into_iter()
            .all(|n| n.is_finite() && n > 0.)
        {
            return Err(WaterError::new(
                "jet",
                "invalid wet area, speed or slot width",
            ));
        }
        // Smooth-pipe estimate using the hydraulic diameter 4A/P.
        let rms = if reynolds > 2300. {
            let intensity = 0.16 * reynolds.powf(-0.125);
            let shear = width.map_or(0., |w| slot_variance(area / w, speed));
            speed * (intensity * intensity + shear / 3.).sqrt()
        } else {
            0.
        };
        Ok(Self {
            flow,
            width,
            length,
            speed,
            rms,
        })
    }

    /// Material distance passing the opening per second in units of 2A/P.
    #[must_use]
    pub fn label_rate(self) -> f64 {
        0.14 * self.speed / self.length
    }

    /// RMS transverse velocity at the integral scale, m/s.
    #[must_use]
    pub fn fluctuation(self) -> f64 {
        self.rms
    }

    /// Transverse displacement, in metres, of an unconstrained jet centre.
    /// Include this in both the wet footprint and the visible trajectory
    /// when the incident flow admits lateral wandering.
    #[must_use]
    pub fn offset(self, label: f64, age: f64) -> [f64; 2] {
        let [weight, k] = MODES.harmonic[0];
        let (s, c) = (k * label).sin_cos();
        let delta = weight * self.spread(age);
        [delta * c, delta * s]
    }

    fn elapsed(self, age: f64) -> f64 {
        age.max(0.) * self.rms / self.length
    }

    /// RMS transverse spread in metres after the given seconds in air.
    /// Ballistic at first, diffusive after an eddy turnover.
    #[must_use]
    pub fn spread(self, age: f64) -> f64 {
        let u = self.elapsed(age);
        self.length * (2. * (u + (-u).exp_m1())).max(0.).sqrt()
    }

    /// Weber number at the integral scale and elapsed eddy turnovers.
    #[must_use]
    pub fn spectrum(self, age: f64) -> [f64; 2] {
        [
            self.rms * self.rms * self.length / CAPILLARY_COEFFICIENT,
            self.elapsed(age),
        ]
    }

    /// Perpendicular offsets from the trajectory in metres, in boundary
    /// order. Supply the release label, seconds in flight and the present
    /// speed in m/s. The area times the speed remains the released flow.
    #[must_use]
    pub fn section(self, label: f64, age: f64, speed: f64) -> [[f64; 2]; JET_SIDES] {
        let area = self.flow / speed;
        if speed <= 0. || !area.is_finite() || area <= 0. {
            return [[0.; 2]; JET_SIDES];
        }
        let radius = (area / PI).sqrt();
        let spread = self.spread(age);
        let amplitudes = MODES.harmonic.map(|[weight, k]| {
            let (s, c) = (k * label).sin_cos();
            [spread * weight * c, spread * weight * s]
        });
        let slot = self.width.map(|width| {
            // Each free edge retreats at the Taylor-Culick speed.
            // Collect the displaced area in the shoulders. Stop at
            // the round section, before an axis inversion.
            let h = area / width;
            let lost = (age.max(0.) * (2. * CAPILLARY_COEFFICIENT / h).sqrt())
                .min((0.5 * width - radius).max(0.));
            let rim = (lost * h / PI).sqrt();
            (0.5 * width - lost, 0.5 * h, rim / rim.hypot(0.5 * h))
        });
        let mut points = MODES.basis.map(|basis| {
            let mut delta = 0.;
            for i in 1..N {
                delta += amplitudes[i][0] * basis[i][0] + amplitudes[i][1] * basis[i][1];
            }
            let [u, v] = basis[0];
            if let Some((a, b, rim)) = slot {
                // Sample along the flat face. Near each edge the raised
                // shoulder rolls around to the underside. Limit transverse
                // motion by the local thickness even as the opening dries.
                let height = b * (1. + rim * u * u) * v.abs().sqrt();
                let shift = delta / (1. + (N as f64 * delta / b).powi(2)).sqrt();
                // The same disturbance turns outward around the two
                // shoulders. Limit it to the angular sampling interval.
                let side = delta / (1. + (N as f64 * delta / a).powi(2)).sqrt();
                [
                    (a + side * u * u) * u,
                    v.signum() * (height + shift * v.abs()),
                ]
            } else {
                let r = radius * (1. + delta / radius.hypot(delta));
                [r * u, r * v]
            }
        });
        // Correct both the mean-square radius and the actual polygonal
        // approximation. The volume flux is identical through every ring.
        let mut twice_area = 0.;
        let mut centroid = [0.; 2];
        for i in 0..JET_SIDES {
            let a = points[i];
            let b = points[(i + 1) % JET_SIDES];
            let area = a[0] * b[1] - a[1] * b[0];
            for j in 0..2 {
                centroid[j] += (a[j] + b[j]) * area;
            }
            twice_area += area;
        }
        let ratio = 2. * area / twice_area;
        let scale = if slot.is_some() {
            [1., ratio]
        } else {
            [ratio.sqrt(); 2]
        };
        for p in &mut points {
            for j in 0..2 {
                p[j] = (p[j] - centroid[j] / (3. * twice_area)) * scale[j];
            }
        }
        points
    }
}

// Invert Compartment::slot for a free opening. At height y the
// relative speed s is sqrt(1-y/head). Water leaving the slot samples
// that profile with density proportional to s² on [b,1]. Factor the
// variance so it also resolves a thin slot under a large head.
// Assign one third to each axis as an estimate of turbulent mixing.
fn slot_variance(effective_height: f64, speed: f64) -> f64 {
    let head = speed * speed / (2. * crate::GRAVITY);
    let b = (1. - 1.5 * effective_height / head).max(0.).cbrt();
    let d = 1. + b + b * b;
    (3. / 80.) * ((1. - b) / d).powi(2) * (1. + b * (4. + b * (10. + b * (4. + b))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GRAVITY;
    #[test]
    fn slot_shear_matches_a_flux_weighted_integral_over_the_wet_opening() {
        let tank = crate::Compartment::new(1., 1., 0.).unwrap();
        let width = 0.36;
        for head in [0.02_f64, 0.11, 0.46, 37.] {
            for depth in [0.0001_f64, 0.015, 0.11, 0.2, 0.48] {
                let inlet = tank.slot(0., depth, width, head).unwrap();
                let speed = inlet.speed(tank.depth_m());
                let variance = slot_variance(inlet.effective_area_m2 / width, speed);
                let mut moment = [0.; 3];
                let steps = 8192;
                for i in 0..steps {
                    let y = (f64::from(i) + 0.5) * depth.min(head) / f64::from(steps);
                    let u = (2. * GRAVITY * (head - y)).sqrt() / speed;
                    moment[0] += u;
                    moment[1] += u * u;
                    moment[2] += u * u * u;
                }
                let expected = moment[2] / moment[0] - (moment[1] / moment[0]).powi(2);
                assert!(
                    (variance - expected).abs() < 2e-7,
                    "{head} {depth} {variance} {expected}"
                );
                assert!(variance > 0.);
            }
        }
    }

    #[test]
    fn draining_and_flooding_keep_their_accepted_area_and_centre() {
        for slot in [false, true] {
            for i in 1..81 {
                let t = f64::from(i) / 80.;
                let area = if slot {
                    0.36 * 0.16 * t.powi(3)
                } else {
                    0.012 * t
                };
                let speed = 3. * t.sqrt();
                let inlet = JetInlet::new(area, speed, slot.then_some(0.36)).expect("wet stream");
                let age = 0.25 * t;
                let u = speed.hypot(age * GRAVITY);
                for phase in [3. * t, 0., 0.71, 1.42, 3.55, 4.9, 5.6] {
                    let p = inlet.section(phase, age, u);
                    let mut a = 0.;
                    let mut centre = [0.; 2];
                    for j in 0..JET_SIDES {
                        let [x, y] = p[j];
                        let [v, w] = p[(j + 1) % JET_SIDES];
                        let da = 0.5 * (x * w - y * v);
                        assert!(
                            da > 0.,
                            "slot {slot} i {i} phase {phase} j {j} at {x},{y} -> {v},{w}"
                        );
                        a += da;
                        centre[0] += (x + v) * da / 3.;
                        centre[1] += (y + w) * da / 3.;
                    }
                    assert!((a * u - area * speed).abs() < area * 1e-12);
                    assert!(centre[0].hypot(centre[1]) < a * 1e-12);
                }
            }
        }
        let optical = 1.
            - MODES
                .harmonic
                .iter()
                .map(|q| q[0] * q[0] * 0.5)
                .sum::<f64>();
        assert!((optical - 0.203).abs() < 0.001);
    }

    #[test]
    fn two_free_edges_draw_in_under_surface_tension_even_without_turbulence() {
        let w = 0.08;
        let h = 0.006;
        let inlet = JetInlet::new(w * h, 0.12, Some(w)).unwrap();
        let retreat = (2. * CAPILLARY_COEFFICIENT / h).sqrt() * 0.06;
        let mouth = inlet.section(0., 0., 0.12);
        let away = inlet.section(1., 0.06, 0.12);
        for side in [0, JET_SIDES / 2] {
            assert!((mouth[side][0].abs() - away[side][0].abs() - retreat).abs() < 1e-12);
        }
        let max = away.iter().map(|p| p[1]).fold(0., f64::max);
        assert!(max > away[JET_SIDES / 4][1]);
        assert_eq!(inlet.offset(1., 0.06), [0.; 2]);
    }

    #[test]
    fn only_a_wet_exit_carries_a_label() {
        for v in [0., -1., f64::INFINITY, f64::NAN] {
            assert!(JetInlet::new(v, 1., None).is_err());
            assert!(JetInlet::new(1., v, None).is_err());
            assert!(JetInlet::new(1., 1., Some(v)).is_err());
        }
        let inlet = JetInlet::new(0.01 * PI, 2., None).unwrap();
        assert!((inlet.label_rate() - 20.).abs() < 1e-12);
        assert_eq!(inlet.spread(0.), 0.);
    }
}
