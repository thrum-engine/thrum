//! A vertical drop and a shallow throw. Each entry transfers its change
//! in vertical momentum to the same water the stone samples.
use glam::DVec3;
use thrum_water::query::{BodyAnswers, BodyQuery, QueryPoint};
use thrum_water_model::{GRAVITY, Impulse, Surface, WATER_DENSITY};
const COLUMN: [f64; 2] = [184.0, 28.0];
pub(super) const FOCUS: [f64; 2] = [COLUMN[0] + 0.5, COLUMN[1] + 0.5];
const ID: u32 = 9;
const DENSITY: f64 = 2700.0;
const MASS: f64 = 1250.0 / GRAVITY;
const ENTRY_TIME: f64 = 1.0;
const PEBBLE: DVec3 = DVec3::new(0.08, 0.016, 0.08);

// The lake also draws a boat and eight floats. Keep their nine reflection
// entries and give the remaining seven to stones, in stable instance order.
const LANES: [f64; 7] = [0.0, 0.56, -0.56, 1.12, -1.12, 1.68, -1.68];
pub(super) const CAPACITY: usize = LANES.len();

pub(super) struct Strike {
    pub(super) impulse: Impulse,
    pub(super) fraction: f64,
    pub(super) work: f64,
    pub(super) along: f64,
    pub(super) cavity: Option<f64>,
}

/// First action on the lake stone course.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StoneStart {
    /// Release a heavy sphere on the opening tick.
    Drop,
    /// Start with undisturbed water and wait for a throw.
    Ready,
}

pub(super) struct Stones {
    start: StoneStart,
    pub(super) items: Vec<Stone>,
    held: [bool; 2],
    level: f64,
}

impl Stones {
    pub(super) fn new(level: f64, start: StoneStart) -> Self {
        Self {
            start,
            items: if start == StoneStart::Drop {
                vec![Stone::launch(0, 0, level, false, 0)]
            } else {
                Vec::new()
            },
            held: [false; 2],
            level,
        }
    }

    fn throw(&mut self, tick: u64, flat: bool) {
        // Keep the first throw on the same track with or without the
        // initial drop. The vacant centre lane can still be filled last.
        let slot = |i| (i + usize::from(self.start == StoneStart::Ready)) % CAPACITY;
        let n = self.items.len();
        if n < CAPACITY {
            self.items
                .push(Stone::launch(slot(n), tick, self.level, flat, 0));
        } else if let Some((i, old)) = self
            .items
            .iter_mut()
            .enumerate()
            .filter(|(_, s)| s.settled)
            .min_by_key(|(_, s)| s.born)
        {
            // Only reuse a resting slot. Its last query can still be in flight.
            *old = Stone::launch(
                slot(i),
                tick,
                self.level,
                flat,
                old.generation.wrapping_add(1),
            );
        }
    }

    pub(super) fn step(
        &mut self,
        tick: u64,
        dt: f64,
        buttons: [bool; 2],
        answers: &[BodyAnswers],
        mut fallback: impl FnMut([f64; 2]) -> (Surface, Option<f64>),
    ) -> Vec<Strike> {
        if tick == 0 {
            self.items.clear();
            if self.start == StoneStart::Drop || buttons.iter().any(|&pressed| pressed) {
                self.throw(tick, buttons[1]);
            }
        } else {
            for (i, down) in buttons.into_iter().enumerate() {
                if down && !self.held[i] {
                    self.throw(tick, i == 1);
                }
            }
        }
        self.held = buttons;
        let mut hits = Vec::new();
        for stone in &mut self.items {
            stone.previous = stone.bottom;
            stone.previous_x = stone.x;
            stone.previous_wet = stone.wetted;
            stone.contact = None;
            stone.flight = 0.;
            if stone.settled || stone.born == tick {
                continue;
            }
            if !stone.under {
                stone.flight = dt;
            }
            if let Some(hit) = stone.advance(tick, dt, answers, &mut fallback) {
                hits.push(hit);
            }
        }
        hits
    }

    pub(super) fn requests(&self, tick: u64, dt: f64) -> impl Iterator<Item = BodyQuery> {
        self.items
            .iter()
            .filter(|s| !s.settled)
            .map(move |s| s.request(tick, dt))
    }
}

#[derive(Clone, Copy)]
struct Touch {
    fraction: f64,
    bottom: DVec3,
}

pub(super) struct Stone {
    id: u32,
    pub(super) born: u64,
    z: f64,
    x: f64,
    previous_x: f64,
    speed: f64,
    flat: bool,
    previous: f64,
    bottom: f64,
    downward: f64,
    under: bool,
    /// Highest wet mark in sphere radii relative to its centre.
    wetted: f64,
    previous_wet: f64,
    flight: f64,
    contact: Option<Touch>,
    settled: bool,
    generation: u32,
}

impl Stone {
    fn launch(slot: usize, born: u64, level: f64, flat: bool, generation: u32) -> Self {
        let id = ID + u32::try_from(slot).expect("stone capacity");
        // Adjacent throws have separate tracks along the bank.
        let z = COLUMN[1] + LANES[slot];
        let (x, bottom, speed, downward) = if flat {
            // Release from the near bank, climbing slightly before the first strike.
            (COLUMN[0] - 8.0, level + 0.48, 10.1, -1.65)
        } else {
            (
                COLUMN[0],
                level + 0.5 * GRAVITY * ENTRY_TIME * ENTRY_TIME,
                0.0,
                0.0,
            )
        };
        Self {
            id,
            born,
            x,
            z,
            previous_x: x,
            speed,
            flat,
            previous: bottom,
            bottom,
            downward,
            under: false,
            wetted: -1.,
            previous_wet: -1.,
            flight: 0.,
            contact: None,
            settled: false,
            generation,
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
        let mut a = DVec3::new(self.previous_x, self.previous, self.z);
        let mut b = DVec3::new(self.x, self.bottom, self.z);
        let mut fraction = alpha;
        let mut duration = self.flight;
        // A chord between two airborne endpoints misses the actual
        // bounce. Reconstruct the two arcs meeting at the contact.
        if let Some(touch) = self.contact {
            if alpha < touch.fraction {
                b = touch.bottom;
                fraction = alpha / touch.fraction;
                duration *= touch.fraction;
            } else if touch.fraction < 1. {
                a = touch.bottom;
                fraction = (alpha - touch.fraction) / (1. - touch.fraction);
                duration *= if self.under { 0. } else { 1. - touch.fraction };
            }
        }
        let mut point = a.lerp(b, fraction);
        point.y += self.radii().y + 0.5 * GRAVITY * duration.powi(2) * fraction * (1. - fraction);
        point
    }

    pub(super) fn wet_mark(&self, alpha: f64) -> f64 {
        if let Some(touch) = self.contact {
            if alpha < touch.fraction {
                return self.previous_wet;
            }
            return self.wetted;
        }
        (self.wetted - self.previous_wet).mul_add(alpha, self.previous_wet)
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "lake coordinates in the GPU query"
    )]
    fn request(&self, tick: u64, dt: f64) -> BodyQuery {
        BodyQuery {
            id: self.id,
            generation: self.generation,
            points: vec![QueryPoint {
                position: [(self.x + 2. * dt * self.speed) as f32, self.z as f32],
                radius: if self.flat { PEBBLE.x as f32 } else { 0.22 },
                use_tick: tick + 2,
            }],
        }
    }
    fn advance(
        &mut self,
        tick: u64,
        dt: f64,
        answers: &[BodyAnswers],
        fallback: impl FnOnce([f64; 2]) -> (Surface, Option<f64>),
    ) -> Option<Strike> {
        self.x += dt * self.speed;
        let answer = answers
            .iter()
            .find(|r| r.id == self.id && r.generation == self.generation);
        let (surface, bed) = super::sample_answer(answer, 0, self.centre(1.0))
            .unwrap_or_else(|| fallback([self.x, self.z]));
        let mass = if self.flat {
            4.0 * std::f64::consts::PI / 3.0 * PEBBLE.element_product() * DENSITY
        } else {
            MASS
        };
        // Approximate normal added mass in deep water. A sphere
        // accelerates half its displaced mass. A thin disc moving
        // broadside entrains water on the scale of its full radius.
        let added = if self.flat {
            (8.0 / 3.0) * WATER_DENSITY * PEBBLE.x.powi(3)
        } else {
            0.5 * WATER_DENSITY * mass / DENSITY
        };
        if self.under {
            // Sink under weight minus displacement and quadratic drag.
            let relative = self.downward + surface.sample.velocity[1];
            let area = std::f64::consts::PI * self.radii().x.powi(2);
            let drag = 0.5 * WATER_DENSITY * area * 0.47 * relative * relative.abs();
            self.downward +=
                dt * (mass * GRAVITY * (1.0 - WATER_DENSITY / DENSITY) - drag) / (mass + added);
            self.bottom -= self.downward * dt;
            if surface.wet {
                let mark = (surface.sample.height - self.bottom) / self.radii().y - 1.;
                self.wetted = self.wetted.max(mark.min(1.));
            }
        } else {
            self.bottom -= dt * (self.downward + 0.5 * GRAVITY * dt);
            self.downward += GRAVITY * dt;
            let surface_y = surface.sample.height;
            if surface.wet && self.bottom <= surface_y + 1e-10 {
                // Find the contact within the tick against the moving tangent
                // plane. At throwing speed a whole tick can span two radii.
                let approach = surface.sample.velocity[1]
                    + surface.sample.slope[0] * (self.speed - surface.sample.velocity[0])
                    - surface.sample.slope[1] * surface.sample.velocity[2];
                let end = (self.downward + approach).max(0.);
                let depth = (surface_y - self.bottom).max(0.);
                let root = (end * end - 2. * GRAVITY * depth).max(0.).sqrt();
                let remaining = ((end - root) / GRAVITY).clamp(0., dt);
                let speed = end - remaining * GRAVITY;
                let entry = self.x - remaining * self.speed;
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
                // The splash runs up the underside. A skip retains the
                // wet band on the way to its next contact.
                let head = speed * speed / (2. * GRAVITY);
                self.wetted = self.wetted.max((head / self.radii().y).min(1.) - 1.);
                self.bottom = surface_y - remaining * approach;
                let fraction = 1. - remaining / dt;
                self.contact = Some(Touch {
                    fraction,
                    bottom: DVec3::new(entry, self.bottom, self.z),
                });
                // A sinking stone keeps moving. Apply one impulse for
                // entraining water, then carry that inertia underwater.
                // The kinetic energy still in the joint motion cannot
                // also feed a burst of surface foam.
                let (normal, effective) = if bounce {
                    (-0.69 * speed, mass)
                } else {
                    (mass * speed / (mass + added), mass + added)
                };
                let outgoing = if bounce { 0.74 * self.speed } else { 0.0 };
                let work = 0.5
                    * (mass * (speed * speed + self.speed * self.speed - outgoing * outgoing)
                        - effective * normal * normal);
                let along = mass * (self.speed - outgoing);
                self.speed = outgoing;
                self.x = entry + remaining * outgoing;
                self.downward = normal - approach;
                let gravity = if bounce { GRAVITY } else { 0. };
                self.bottom -= remaining * (self.downward + 0.5 * gravity * remaining);
                self.downward += remaining * gravity;
                self.generation = self.generation.wrapping_add(1);
                return Some(Strike {
                    fraction,
                    impulse: Impulse {
                        id: (u64::from(self.id) << 32) | u64::from(self.generation),
                        place: [entry, self.z],
                        tick,
                        vertical: mass * (speed - normal),
                        radius: self.radii().x,
                    },
                    work,
                    along,
                    cavity: (!self.flat
                        && bed.is_none_or(|floor| surface_y - floor > 2. * Self::radius()))
                    .then(Self::radius),
                });
            }
        }
        if let Some(bed) = bed.filter(|h| self.bottom <= *h) {
            self.bottom = bed;
            self.downward = 0.0;
            self.speed = 0.0;
            self.settled = true;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn still(_: [f64; 2]) -> (Surface, Option<f64>) {
        (
            Surface {
                wet: true,
                body: Some(0),
                ..Surface::default()
            },
            Some(-2.0),
        )
    }

    #[test]
    fn the_control_throw_starts_on_the_same_track_in_still_water() {
        let mut alone = Stones::new(0., StoneStart::Ready);
        let mut mixed = Stones::new(0., StoneStart::Drop);
        for tick in 0..=144 {
            let press = [false, tick == 144];
            assert!(alone.step(tick, 1. / 60., press, &[], still).is_empty());
            let entries = mixed.step(tick, 1. / 60., press, &[], still);
            assert_eq!(entries.len(), usize::from(tick == 60));
        }
        assert_eq!(alone.items.len(), 1);
        assert!(alone.items[0].flat);
        assert_eq!(alone.items[0].centre(1.), mixed.items[1].centre(1.));
        assert_eq!(alone.items[0].id, mixed.items[1].id);
    }

    #[test]
    fn both_arcs_touch_at_the_same_instant_that_the_stone_gets_wet() {
        for hz in [30_u32, 60, 90, 120] {
            let dt = 1. / f64::from(hz);
            let mut cast = Stones::new(0., StoneStart::Ready);
            let flight = (1.65 + (1.65_f64.powi(2) + 2. * GRAVITY * 0.48).sqrt()) / GRAVITY;
            let (tick, hit) = (0..hz)
                .find_map(|tick| {
                    let hits = cast.step(u64::from(tick), dt, [false, true], &[], still);
                    hits.into_iter().next().map(|hit| (tick, hit))
                })
                .expect("first contact");
            let stone = &cast.items[0];
            let at = hit.fraction;
            assert!(at > 0. && at < 1.);
            let time = (f64::from(tick) - 1. + at) * dt;
            assert!((time - flight).abs() < 1e-10);
            let point = stone.centre(at);
            assert!((point.x - hit.impulse.place[0]).abs() < 1e-10);
            assert!((point.y - PEBBLE.y).abs() < 1e-10);
            let incoming = 0.5 * at;
            let outgoing = f64::midpoint(1., at);
            assert!(stone.centre(incoming).y > point.y);
            assert!(stone.centre(outgoing).y > point.y);
            assert_eq!(stone.wet_mark(incoming), -1.);
            assert!(stone.wet_mark(outgoing) > -1.);
        }
    }

    #[test]
    fn rebound_positions_and_momentum_are_independent_of_tick_size() {
        let flight = |hz: u32| {
            let mut stones = Stones::new(0., StoneStart::Drop);
            (0..hz * 4)
                .flat_map(|tick| {
                    stones.step(
                        u64::from(tick),
                        1. / f64::from(hz),
                        [false, true],
                        &[],
                        still,
                    )
                })
                .collect::<Vec<_>>()
        };
        let reference = flight(120);
        let mass = 4. * std::f64::consts::PI / 3. * PEBBLE.element_product() * DENSITY;
        assert!(reference.len() > 2);
        for hz in [30, 60, 90] {
            let hits = flight(hz);
            assert_eq!(hits.len(), reference.len(), "{hz} Hz");
            let mut momentum = mass * 10.1;
            for (hit, expected) in hits.iter().zip(&reference) {
                momentum -= hit.along;
                assert!((hit.impulse.place[0] - expected.impulse.place[0]).abs() < 1e-8);
                assert!((hit.impulse.vertical - expected.impulse.vertical).abs() < 1e-8);
                assert!((hit.work - expected.work).abs() < 1e-8);
            }
            assert!(momentum.abs() < 1e-8);
        }
    }

    #[test]
    fn skipping_during_the_drop_does_not_replace_it_or_repeat_while_held() {
        let mut stones = Stones::new(0., StoneStart::Drop);
        let dt = 1. / 60.;
        let mut impacts = Vec::new();
        for tick in 0..300 {
            impacts.extend(stones.step(tick, dt, [false, tick >= 20], &[], still));
            if tick == 30 {
                let requests: Vec<_> = stones.requests(tick, dt).collect();
                assert_eq!(requests.len(), 2);
                assert_ne!(requests[0].id, requests[1].id);
                let first = &stones.items[0];
                assert_eq!(first.born, 0);
                assert!((first.bottom - 0.375 * GRAVITY).abs() < 1e-8);
                assert!(stones.items[1].x < first.x);
            }
        }
        let heavy: Vec<_> = impacts
            .iter()
            .filter(|hit| hit.impulse.place == COLUMN)
            .collect();
        assert_eq!(heavy.len(), 1);
        assert_eq!(heavy[0].impulse.tick, 60);
        let ids = impacts
            .iter()
            .map(|hit| hit.impulse.id)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ids.len(), impacts.len());
        assert!(impacts.len() >= 4);
        assert_eq!(stones.items.len(), 2);
        assert!(stones.items.iter().all(|s| s.settled));
        assert_eq!(stones.items[0].bottom, -2.);
    }

    #[test]
    fn only_a_settled_slot_is_reused_and_its_old_answer_expires() {
        let mut stones = Stones::new(0., StoneStart::Drop);
        for tick in 1..=12 {
            stones.throw(tick, false);
        }
        assert_eq!(stones.items.len(), CAPACITY);
        assert_eq!(stones.items[0].born, 0);
        stones.items[1].settled = true;
        let old = stones.items[1].generation;
        stones.throw(14, true);
        let new = &stones.items[1];
        assert_eq!(new.born, 14);
        assert_ne!(new.generation, old);
        assert_eq!(stones.items[0].born, 0);
    }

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
        let mut stones = Stones::new(0., StoneStart::Drop);
        let mut hits = Vec::new();
        for tick in 0..400 {
            for hit in stones.step(
                tick,
                1.0 / 60.0,
                [(160..350).contains(&tick), false],
                &[],
                surface,
            ) {
                let stone = stones.items.last().expect("thrown");
                let Strike {
                    impulse: impact,
                    work,
                    along,
                    cavity,
                    fraction,
                } = hit;
                assert!((fraction - 1.).abs() < 1e-8);
                assert_eq!(cavity, Some(Stone::radius()));
                assert_eq!(along, 0.);
                let entrained =
                    2. * std::f64::consts::PI * Stone::radius().powi(3) * WATER_DENSITY / 3.;
                let moving = 0.5 * stone.downward.powi(2) * (MASS + entrained);
                assert!(stone.downward > 0. && stone.downward < GRAVITY);
                assert!((work + moving - 0.5 * MASS * GRAVITY.powi(2)).abs() < 1e-8);
                assert!((impact.vertical - entrained * stone.downward).abs() < 1e-8);
                assert!((impact.vertical + MASS * stone.downward - 1250.).abs() < 1e-8);
                hits.push(impact);
            }
            assert!(stones.items.iter().all(|s| s.bottom >= -2.0));
        }
        assert_eq!(hits.len(), 2);
        for (hit, expected) in hits.iter().zip([60, 220]) {
            assert_eq!(hit.tick, expected);
            assert!(hit.vertical > 0.0);
        }
        assert_eq!(stones.items.len(), 2);
        assert!(
            stones
                .items
                .iter()
                .all(|s| (s.bottom + 2.0).abs() < 1e-8 && s.settled)
        );
        assert_eq!(stones.requests(400, 1. / 60.).count(), 0);
    }

    #[test]
    fn a_shallow_throw_loses_speed_at_each_contact_and_finally_sinks() {
        let mut stones = Stones::new(0., StoneStart::Drop);
        let mut hits = Vec::new();
        let mut wet = -1.;
        for tick in 0..360 {
            for hit in stones.step(tick, 1. / 60., [false, true], &[], |_| {
                (
                    Surface {
                        wet: true,
                        ..Surface::default()
                    },
                    Some(-1.),
                )
            }) {
                let Strike {
                    impulse: impact,
                    work,
                    along,
                    cavity,
                    ..
                } = hit;
                assert_eq!(cavity, None);
                assert!(along > 0.);
                assert!(work.is_finite() && work > 0.0);
                hits.push(impact);
            }
            let mark = stones.items[0].wetted;
            if hits.is_empty() {
                assert_eq!(mark, -1.);
            } else {
                assert!(mark > -1. && mark >= wet);
            }
            wet = mark;
        }
        assert_eq!(wet, 1.);
        assert!(hits.len() >= 3);
        for pair in hits.windows(2) {
            assert!(pair[0].place[0] < pair[1].place[0]);
            assert!(pair[0].vertical > pair[1].vertical && pair[1].vertical > 0.);
            assert!(pair[0].tick + 1 < pair[1].tick);
        }
        assert_eq!(stones.items[0].bottom, -1.);
    }
}
