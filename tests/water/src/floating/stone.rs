//! A vertical drop and a shallow throw. Each entry transfers its change
//! in vertical momentum to the same water the stone samples.
use glam::DVec3;
use thrum_water::query::{BodyAnswers, BodyQuery, QueryPoint};
use thrum_water_model::{GRAVITY, Impulse, Surface, WATER_DENSITY};
const COLUMN: [f64; 2] = [184.0, 28.0];
const ID: u32 = 9;
const DENSITY: f64 = 2700.0;
const MASS: f64 = 1250.0 / GRAVITY;
const ENTRY_TIME: f64 = 1.0;
const PEBBLE: DVec3 = DVec3::new(0.08, 0.016, 0.08);
pub(super) struct Stone {
    x: f64,
    previous_x: f64,
    speed: f64,
    flat: bool,
    previous: f64,
    bottom: f64,
    downward: f64,
    under: bool,
    held: bool,
    generation: u32,
}

impl Stone {
    pub(super) fn new(level: f64) -> Self {
        let bottom = level + 0.5 * GRAVITY * ENTRY_TIME * ENTRY_TIME;
        Self {
            x: COLUMN[0],
            previous_x: COLUMN[0],
            speed: 0.0,
            flat: false,
            previous: bottom,
            bottom,
            downward: 0.0,
            under: false,
            held: false,
            generation: 0,
        }
    }

    pub(super) fn radius() -> f64 {
        (3.0 * MASS / (4.0 * std::f64::consts::PI * DENSITY)).cbrt()
    }

    pub(super) fn radii(&self) -> DVec3 {
        if self.flat {
            PEBBLE
        } else {
            DVec3::splat(Self::radius())
        }
    }

    pub(super) fn centre(&self, alpha: f64) -> DVec3 {
        let y = (self.bottom - self.previous).mul_add(alpha, self.previous);
        let x = (self.x - self.previous_x).mul_add(alpha, self.previous_x);
        DVec3::new(x, y + self.radii().y, COLUMN[1])
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "lake coordinates in the GPU query"
    )]
    pub(super) fn request(&self, tick: u64) -> BodyQuery {
        BodyQuery {
            id: ID,
            generation: self.generation,
            points: vec![QueryPoint {
                position: [self.x as f32, COLUMN[1] as f32],
                radius: if self.flat { PEBBLE.x as f32 } else { 0.22 },
                use_tick: tick + 2,
            }],
        }
    }
    pub(super) fn step(
        &mut self,
        tick: u64,
        dt: f64,
        release: bool,
        skip: bool,
        answers: &[BodyAnswers],
        fallback: impl FnOnce([f64; 2]) -> (Surface, Option<f64>),
    ) -> Option<Impulse> {
        let answer = answers
            .iter()
            .find(|r| r.id == ID && r.generation == self.generation);
        let (surface, bed) = super::sample_answer(answer, 0, self.centre(1.0))
            .unwrap_or_else(|| fallback([self.x, COLUMN[1]]));
        if tick == 0 || ((release || skip) && !self.held) {
            let generation = self.generation.wrapping_add(1);
            *self = Self::new(surface.sample.height);
            if skip {
                self.flat = true;
                self.speed = 8.5;
                self.x = COLUMN[0] - 4.8;
                self.previous_x = self.x;
                self.bottom = surface.sample.height + 0.32;
                self.previous = self.bottom;
            }
            self.generation = generation;
            self.held = release || skip;
            return None;
        }
        self.held = release || skip;
        self.previous = self.bottom;
        self.previous_x = self.x;
        self.x += dt * self.speed;
        let mass = if self.flat {
            4.0 * std::f64::consts::PI / 3.0 * PEBBLE.element_product() * DENSITY
        } else {
            MASS
        };
        if self.under {
            // Sink under weight minus displacement and quadratic drag.
            let relative = self.downward + surface.sample.velocity[1];
            let area = std::f64::consts::PI * self.radii().x.powi(2);
            let drag = 0.5 * WATER_DENSITY * area * 0.47 * relative * relative.abs() / mass;
            self.downward += dt * (GRAVITY * (1.0 - WATER_DENSITY / DENSITY) - drag);
            self.bottom -= self.downward * dt;
        } else {
            self.bottom -= dt * (self.downward + 0.5 * GRAVITY * dt);
            self.downward += GRAVITY * dt;
            let surface_y = surface.sample.height;
            if surface.wet && self.bottom <= surface_y + 1e-10 {
                let speed = (self.downward + surface.sample.velocity[1]).max(0.0);
                // A flat, spinning stone can plane on the surface only while
                // the incidence is shallow and dynamic lift exceeds weight.
                let lift = 0.5
                    * WATER_DENSITY
                    * self.speed.powi(2)
                    * std::f64::consts::PI
                    * PEBBLE.x.powi(2)
                    * 0.18;
                let bounce = speed < self.speed * 0.42 && lift > mass * GRAVITY && speed > 0.35;
                self.under = !bounce;
                self.bottom = surface_y;
                let rebound = if bounce { 0.69 * speed } else { 0.0 };
                self.speed *= if bounce { 0.74 } else { 0.0 };
                self.downward = -surface.sample.velocity[1] - rebound;
                self.generation = self.generation.wrapping_add(1);
                return Some(Impulse {
                    id: u64::from(self.generation),
                    place: [self.x, COLUMN[1]],
                    tick,
                    vertical: mass * (speed + rebound),
                    radius: if self.flat { PEBBLE.x } else { 0.58 },
                });
            }
        }
        if let Some(bed) = bed.filter(|h| self.bottom <= *h) {
            self.bottom = bed;
            self.downward = 0.0;
            self.speed = 0.0;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_momentum_transfer_per_entry_including_a_held_control() {
        let surface = |_| {
            (
                Surface {
                    wet: true,
                    body: Some(0),
                    ..Surface::default()
                },
                Some(-2.0),
            )
        };
        let mut stone = Stone::new(0.0);
        let mut hits = Vec::new();
        for tick in 0..400 {
            if let Some(hit) = stone.step(
                tick,
                1.0 / 60.0,
                (160..350).contains(&tick),
                false,
                &[],
                surface,
            ) {
                hits.push(hit);
            }
            assert!(stone.bottom >= -2.0);
        }
        assert_eq!(hits.len(), 2);
        for (hit, expected) in hits.iter().zip([60, 220]) {
            assert_eq!(hit.tick, expected);
            assert!((hit.vertical - 1250.0).abs() < 1e-8);
        }
        assert!((stone.bottom + 2.0).abs() < 1e-8);
    }

    #[test]
    fn a_shallow_throw_loses_speed_at_each_contact_and_finally_sinks() {
        let mut stone = Stone::new(0.);
        let mut hits = Vec::new();
        for tick in 0..360 {
            if let Some(hit) = stone.step(tick, 1. / 60., false, true, &[], |_| {
                (
                    Surface {
                        wet: true,
                        ..Surface::default()
                    },
                    Some(-1.),
                )
            }) {
                hits.push(hit);
            }
        }
        assert!(hits.len() >= 3);
        for pair in hits.windows(2) {
            assert!(pair[0].place[0] < pair[1].place[0]);
            assert!(pair[0].vertical > pair[1].vertical && pair[1].vertical > 0.);
            assert!(pair[0].tick + 1 < pair[1].tick);
        }
        assert_eq!(stone.bottom, -1.);
    }
}
