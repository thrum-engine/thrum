//! A drinking cup on the pier, fed by a slow off-centre drip.
use glam::{Vec3, vec3};
use std::f64::consts::PI;
use thrum_water_model::{Compartment, CylindricalSlosh, GRAVITY, SurfaceTransfer};

pub(in crate::floating) const BASE: Vec3 = vec3(0.72, 0.535, -1.42);
pub(in crate::floating) const RADIUS: f64 = 0.04;
pub(in crate::floating) const HEIGHT: f64 = 0.085;
const AREA: f64 = PI * RADIUS * RADIUS;
const RELEASE: f64 = 0.19;
const DROP: f64 = 0.004;
const VOLUME: f64 = 4. / 3. * PI * DROP * DROP * DROP;
const OFFSET: [f64; 2] = [-0.015, 0.007];

pub(in crate::floating) struct Cup {
    liquid: Compartment,
    pub(in crate::floating) waves: CylindricalSlosh<10, 40>,
    previous_depth: f64,
    time: f64,
    next: f64,
}

impl Default for Cup {
    fn default() -> Self {
        let depth = 0.065;
        Self {
            liquid: Compartment::new(AREA, HEIGHT, AREA * depth).expect("cup dimensions"),
            waves: CylindricalSlosh::new(RADIUS).expect("cup radius"),
            previous_depth: depth,
            time: 0.,
            next: 0.42,
        }
    }
}

impl Cup {
    pub(super) fn advance(&mut self, dt: f64) {
        self.previous_depth = self.liquid.depth_m();
        self.time += dt;
        let flight = (2. * (RELEASE - DROP - self.previous_depth) / GRAVITY).sqrt();
        let mut pulses = None;
        if self.time >= self.next + flight {
            let receipt = self.liquid.advance(dt, VOLUME, []).expect("falling drop");
            pulses = Some(SurfaceTransfer {
                position: OFFSET,
                volume_m3: receipt.supplied_m3,
                radius_m: DROP,
                downward_mps: GRAVITY * flight,
                ..SurfaceTransfer::default()
            });
            self.next += 1.15;
        }
        self.waves
            .advance(dt, &self.liquid, pulses.as_slice())
            .expect("cup slosh");
    }

    pub(in crate::floating) fn depth(&self, alpha: f64) -> f64 {
        self.previous_depth + (self.liquid.depth_m() - self.previous_depth) * alpha
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "cup coordinates in rendering precision"
    )]
    pub(in crate::floating) fn droplet(&self) -> Option<(Vec3, Vec3, f32)> {
        let age = self.time - self.next;
        (age >= 0.).then(|| {
            let height = RELEASE - 0.5 * GRAVITY * age * age;
            (
                BASE + vec3(OFFSET[0] as f32, height as f32, OFFSET[1] as f32),
                Vec3::NEG_Y * (GRAVITY * age) as f32,
                DROP as f32,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drop_only_adds_its_volume_and_excites_the_cup_on_arrival() {
        let mut cup = Cup::default();
        let start = cup.liquid.volume_m3();
        for _ in 0..32 {
            cup.advance(1. / 60.);
        }
        assert!(cup.droplet().is_some());
        assert_eq!(cup.liquid.volume_m3(), start);
        for _ in 0..5 {
            cup.advance(1. / 60.);
        }
        assert!(cup.droplet().is_none());
        assert!((cup.liquid.volume_m3() - start - VOLUME).abs() < 1e-16);
        assert!(
            cup.waves
                .field(1.)
                .iter()
                .flatten()
                .any(|v| v[1].abs() > 1e-6)
        );
    }
}
