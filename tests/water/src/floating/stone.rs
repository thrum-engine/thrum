//! Free solids. Each entry transfers its change in vertical momentum
//! to the same water that the body samples.
pub(super) mod blocks;
use glam::DVec3;
use std::sync::Arc;
use thrum_water::query::{BodyAnswers, BodyQuery, QueryPoint};
use thrum_water_model::{GRAVITY, Surface, TranslatingSolid, WaterEntry};
const COLUMN: [f64; 2] = [184.0, 28.0];
const FOCUS: [f64; 2] = [COLUMN[0] + 0.5, COLUMN[1] + 0.5];
pub(super) const OFFSHORE: f32 = 11.;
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
    pub(super) id: u64,
    pub(super) tick: u64,
    pub(super) fraction: f64,
    pub(super) entry: Arc<WaterEntry>,
}

/// First action on the lake stone course.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StoneStart {
    /// Release a heavy sphere on the opening tick.
    Drop,
    /// Repeat the drop far enough from the bank for the full descent.
    Deep,
    /// Start with undisturbed water and wait for a throw.
    Ready,
    /// Drop four equally sized boxes with increasing ballast.
    Ballast,
}

impl StoneStart {
    pub(super) fn focus(self) -> [f64; 2] {
        [FOCUS[0], self.channel() + 0.5]
    }

    fn channel(self) -> f64 {
        if self == Self::Deep {
            COLUMN[1] - f64::from(OFFSHORE)
        } else {
            COLUMN[1]
        }
    }
}

pub(super) struct Pose {
    pub(super) centre: DVec3,
    pub(super) rotation: glam::DQuat,
    pub(super) radii: DVec3,
    pub(super) extents: DVec3,
}

pub(super) struct Stones {
    pub(super) cargo: Option<Box<blocks::Group>>,
    start: StoneStart,
    pub(super) items: Vec<Stone>,
    held: [bool; 2],
    level: f64,
}

impl Stones {
    pub(super) fn new(level: f64, start: StoneStart) -> Self {
        Self {
            start,
            items: match start {
                StoneStart::Drop | StoneStart::Deep => {
                    vec![Stone::launch(start, 0, 0, level, false, 0)]
                }
                StoneStart::Ready | StoneStart::Ballast => Vec::new(),
            },
            cargo: None,
            held: [false; 2],
            level,
        }
    }

    pub(super) fn lake(level: f64, start: StoneStart, bed: &thrum_water_model::Bed) -> Self {
        let mut field = Self::new(level, start);
        if start == StoneStart::Ballast {
            field.cargo = Some(Box::new(blocks::Group::new(level, bed)));
        }
        field
    }

    pub(super) fn boxes(&self) -> bool {
        self.cargo.is_some()
    }

    pub(super) fn poses(&self, alpha: f64) -> impl Iterator<Item = Pose> {
        self.items
            .iter()
            .map(move |s| Pose {
                centre: s.centre(alpha),
                rotation: glam::DQuat::from_rotation_z(s.tilt()),
                radii: s.radii(),
                extents: s.extents(),
            })
            .chain(self.cargo.iter().flat_map(move |b| b.poses(alpha)))
    }

    pub(super) fn wet_mark(&self, index: usize, alpha: f64) -> f64 {
        match &self.cargo {
            Some(group) => group.wet_mark(index, alpha),
            None => self.items[index].wet_mark(alpha),
        }
    }

    fn throw(&mut self, tick: u64, flat: bool) {
        // Keep the first throw on the same track with or without the
        // initial drop. The vacant centre lane can still be filled last.
        let slot = |i| (i + usize::from(self.start == StoneStart::Ready)) % CAPACITY;
        let n = self.items.len();
        if n < CAPACITY {
            self.items.push(Stone::launch(
                self.start,
                slot(n),
                tick,
                self.level,
                flat,
                0,
            ));
        } else if let Some((i, old)) = self
            .items
            .iter_mut()
            .enumerate()
            .filter(|(_, s)| s.settled)
            .min_by_key(|(_, s)| s.born)
        {
            // Only reuse a resting slot. Its last query can still be in flight.
            *old = Stone::launch(
                self.start,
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
        if let Some(group) = &mut self.cargo {
            group.step(tick, dt, answers, &mut fallback);
            return Vec::new();
        }
        if tick == 0 {
            self.items.clear();
            if matches!(self.start, StoneStart::Drop | StoneStart::Deep)
                || buttons.iter().any(|&pressed| pressed)
            {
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
            stone.frozen = stone.settled;
            if stone.settled || stone.born == tick {
                continue;
            }
            stone.advance(dt, answers, &mut fallback);
            for (fraction, entry) in stone.motion.entries() {
                stone.generation = stone.generation.wrapping_add(1);
                hits.push(Strike {
                    id: (u64::from(stone.id) << 32) | u64::from(stone.generation),
                    tick,
                    fraction,
                    entry,
                });
            }
        }
        hits
    }

    pub(super) fn requests(&self, tick: u64, dt: f64) -> impl Iterator<Item = BodyQuery> {
        self.items
            .iter()
            .filter(|s| !s.settled)
            .map(move |s| s.request(tick, dt))
            .chain(self.cargo.iter().flat_map(move |b| b.requests(tick, dt)))
    }
}

pub(super) struct Stone {
    id: u32,
    pub(super) born: u64,
    axes: DVec3,
    tilt: f64,
    motion: TranslatingSolid,
    settled: bool,
    frozen: bool,
    generation: u32,
}

impl Stone {
    fn launch(
        start: StoneStart,
        slot: usize,
        born: u64,
        level: f64,
        flat: bool,
        generation: u32,
    ) -> Self {
        let id = ID + u32::try_from(slot).expect("stone capacity");
        let (x, bottom, velocity) = if flat {
            (COLUMN[0] - 8., level + 0.48, [10.1, 1.65, 0.])
        } else {
            (
                COLUMN[0],
                level + 0.5 * GRAVITY * ENTRY_TIME * ENTRY_TIME,
                [0.; 3],
            )
        };
        let z = start.channel() + LANES[slot];
        let r = Self::axes(flat);
        let mass = 4. * std::f64::consts::PI / 3. * r.element_product() * DENSITY;
        // A fast spin holds the tilt over the short passage. The geometry
        // is the only distinction the water sees between the two releases.
        let (s, c) = Self::angle(flat).sin_cos();
        let axes = [
            [c * r.x, s * r.x, 0.],
            [-s * r.y, c * r.y, 0.],
            [0., 0., r.z],
        ];
        let height = (s * r.x).hypot(c * r.y);
        let motion = TranslatingSolid::ellipsoid(axes, 6, mass, [x, bottom + height, z], velocity)
            .expect("positive finite axes and mass");
        Self {
            id,
            born,
            axes: r,
            tilt: Self::angle(flat),
            motion,
            settled: false,
            frozen: false,
            generation,
        }
    }

    pub(super) fn radius() -> f64 {
        (3. * MASS / (4. * std::f64::consts::PI * DENSITY)).cbrt()
    }

    fn axes(flat: bool) -> DVec3 {
        if flat {
            PEBBLE
        } else {
            DVec3::splat(Self::radius())
        }
    }

    pub(super) fn radii(&self) -> DVec3 {
        self.axes
    }

    fn angle(flat: bool) -> f64 {
        if flat { 20_f64.to_radians() } else { 0. }
    }

    pub(super) fn tilt(&self) -> f64 {
        self.tilt
    }

    pub(super) fn extents(&self) -> DVec3 {
        let (s, c) = self.tilt().sin_cos();
        let r = self.radii();
        DVec3::new((c * r.x).hypot(s * r.y), (s * r.x).hypot(c * r.y), r.z)
    }

    pub(super) fn centre(&self, alpha: f64) -> DVec3 {
        DVec3::from_array(self.motion.at(if self.frozen { 1. } else { alpha }).centre)
    }

    pub(super) fn wet_mark(&self, alpha: f64) -> f64 {
        self.motion.wet_height(if self.frozen { 1. } else { alpha }) / self.extents().y
    }

    pub(super) fn displace(&self, water: &thrum_water::interaction::Mailbox, tick: u64) {
        if self.frozen {
            return;
        }
        for v in self.motion.displacements() {
            let id = (1u64 << 63) | (u64::from(self.id) << 1) | u64::from(v.volume < 0.);
            water.post_displacement(id, tick, self.motion.radius(), v);
        }
    }

    fn predicted(&self, dt: f64) -> [f64; 2] {
        let p = self.motion.at(1.);
        [
            p.centre[0] + dt * p.velocity[0],
            p.centre[2] + dt * p.velocity[2],
        ]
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
                position: self.predicted(2. * dt).map(|p| p as f32),
                radius: self.radii().x as f32,
                use_tick: tick + 2,
            }],
        }
    }

    fn advance(
        &mut self,
        dt: f64,
        answers: &[BodyAnswers],
        fallback: impl FnOnce([f64; 2]) -> (Surface, Option<f64>),
    ) {
        let at = self.predicted(dt);
        let answer = answers
            .iter()
            .find(|r| r.id == self.id && r.generation == self.generation);
        let (surface, bed) = super::sample_answer(answer, 0, DVec3::new(at[0], 0., at[1]))
            .unwrap_or_else(|| fallback(at));
        self.motion
            .advance(dt, at, &surface, bed)
            .expect("finite water and analytic lake bed");
        // Only a sinker on this fixed bed can retire its water query.
        self.settled = self.motion.stopped() && !self.motion.can_float();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    impl Strike {
        fn place(&self) -> [f64; 2] {
            let [x, _, z] = self.entry.at(0.).centre;
            [x, z]
        }
        fn impulse(&self) -> DVec3 {
            self.entry
                .loads()
                .map(|p| DVec3::from_array(p.impulse))
                .sum()
        }
        fn loss(&self) -> f64 {
            self.entry.loads().map(|p| p.loss).sum()
        }
    }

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
        assert!(alone.items[0].tilt() > 0.);
        assert_eq!(alone.items[0].centre(1.), mixed.items[1].centre(1.));
        assert_eq!(alone.items[0].id, mixed.items[1].id);
    }

    #[test]
    fn the_tilted_stone_touches_then_cuts_into_the_water_and_emerges() {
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
            assert!((point.x - hit.place()[0]).abs() < 1e-10);
            assert!((point.y - stone.extents().y).abs() < 1e-10);
            let incoming = 0.5 * at;
            let outgoing = f64::midpoint(1., at);
            assert!(stone.centre(incoming).y > point.y);
            assert!(stone.centre(outgoing).y < point.y);
            let finish = hit.entry.last();
            assert!(finish.centre[0] > point.x + 0.20);
            assert!(finish.velocity[1] > 0.);
            assert_eq!(hit.entry.end(), thrum_water_model::EntryEnd::Clear);
            assert!((stone.wet_mark(incoming) + 1.).abs() < 1e-12);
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
                momentum += hit.impulse().x;
                assert!((hit.place()[0] - expected.place()[0]).abs() < 1e-8);
                assert!((hit.impulse() - expected.impulse()).length() < 1e-8);
                assert!((hit.loss() - expected.loss()).abs() < 1e-8);
                // A sinking body now carries residual momentum into its
                // submerged motion. Include that in the balance.
                assert!((momentum - mass * hit.entry.last().velocity[0]).abs() < 1e-8);
            }
        }
    }

    #[test]
    fn skipping_during_the_drop_does_not_replace_it_or_repeat_while_held() {
        let mut stones = Stones::new(0., StoneStart::Drop);
        let dt = 1. / 60.;
        let mut impacts = Vec::new();
        for tick in 0..420 {
            impacts.extend(stones.step(tick, dt, [false, tick >= 20], &[], still));
            if tick == 30 {
                let requests: Vec<_> = stones.requests(tick, dt).collect();
                assert_eq!(requests.len(), 2);
                assert_ne!(requests[0].id, requests[1].id);
                let first = &stones.items[0];
                assert_eq!(first.born, 0);
                assert!((first.centre(1.).y - first.extents().y - 0.375 * GRAVITY).abs() < 1e-8);
                assert!(stones.items[1].centre(1.).x < first.centre(1.).x);
            }
        }
        let heavy: Vec<_> = impacts.iter().filter(|hit| hit.place() == COLUMN).collect();
        assert_eq!(heavy.len(), 1);
        assert_eq!(heavy[0].tick, 60);
        let ids = impacts
            .iter()
            .map(|hit| hit.id)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ids.len(), impacts.len());
        assert!(impacts.len() >= 4);
        assert_eq!(stones.items.len(), 2);
        assert!(stones.requests(420, dt).next().is_none());
        assert!(stones.items.iter().all(|s| s.settled));
        assert!((stones.items[0].centre(1.).y - Stone::radius() + 2.).abs() < 1e-9);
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
                assert!((hit.fraction - 1.).abs() < 1e-8);
                let initial = hit.entry.at(0.);
                let end = hit.entry.last();
                let j = hit.impulse();
                let wet = hit.entry.cavity_radius(55_f64.to_radians());
                assert!(wet > 0.95 * Stone::radius());
                assert!(j.x.abs() < 1e-10 && j.z.abs() < 1e-10);
                assert!(end.velocity[1] < 0. && end.velocity[1] > initial.velocity[1]);
                assert!(
                    (j.y - MASS * (end.velocity[1] - initial.velocity[1] + GRAVITY * end.time))
                        .abs()
                        < 1e-8
                );
                let work_gravity = MASS * GRAVITY * (initial.centre[1] - end.centre[1]);
                let surrendered =
                    0.5 * MASS * (initial.velocity[1].powi(2) - end.velocity[1].powi(2))
                        + work_gravity;
                // Hydrostatic pressure stores part of the work in displaced water.
                assert!(hit.loss() > 0. && hit.loss() < surrendered);
                hits.push(hit);
            }
            assert!(
                stones
                    .items
                    .iter()
                    .all(|s| s.centre(1.).y - s.extents().y >= -2.0 - 1e-9)
            );
        }
        assert_eq!(hits.len(), 2);
        for (hit, expected) in hits.iter().zip([60, 220]) {
            assert_eq!(hit.tick, expected);
            assert!(hit.impulse().y > 0.);
        }
        assert_eq!(stones.items.len(), 2);
        assert!(
            stones
                .items
                .iter()
                .all(|s| (s.centre(1.).y - s.extents().y + 2.0).abs() < 1e-8 && s.settled)
        );
        assert_eq!(stones.requests(400, 1. / 60.).count(), 0);
    }

    #[test]
    fn support_after_entry_covers_the_remaining_motion_exactly_once() {
        let mut stones = Stones::new(0., StoneStart::Ready);
        let mut until = 0.;
        let mut supported = 0;
        let dt = 1. / 60.;
        let mass = 4. * std::f64::consts::PI / 3. * PEBBLE.element_product() * DENSITY;
        for tick in 0_u32..420 {
            let time = f64::from(tick) * dt;
            let hits = stones.step(u64::from(tick), dt, [false, true], &[], still);
            for hit in hits {
                until = time + (hit.fraction - 1.) * dt + hit.entry.last().time;
            }
            let stone = &stones.items[0];
            let pressure =
                thrum_water::interaction::BodyPressure::from_solid(stone.id, &stone.motion);
            if !stone.frozen {
                for swept in stone.motion.displacements() {
                    assert!(time - dt + swept.fraction * dt >= until - 1.0e-12);
                }
            }
            if let Some(load) = pressure {
                let body = &stone.motion;
                assert!(time > until);
                for reaction in body.surface_loads() {
                    assert!(time - dt + reaction.time >= until);
                }
                if time - dt >= until && body.at(1.).centre[1] > -stone.extents().y {
                    let change = body.at(1.).velocity[1] - body.at(0.).velocity[1];
                    assert!((load.force - mass * (change / dt + GRAVITY)).abs() < 1e-8);
                    supported += 1;
                }
            }
            if stone.centre(0.).y < -stone.extents().y && stone.centre(1.).y < -stone.extents().y {
                assert!(pressure.is_none());
            }
        }
        assert!(supported > 15);
        assert!(stones.items[0].settled);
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
                assert_eq!(hit.entry.cavity_radius(55_f64.to_radians()), 0.);
                assert!(hit.impulse().x < 0.);
                assert!(hit.loss().is_finite() && hit.loss() > 0.);
                hits.push(hit);
            }
            let mark = stones.items[0].wet_mark(1.);
            if hits.is_empty() {
                assert!((mark + 1.).abs() < 1e-12);
            } else {
                assert!(mark > -1. && mark >= wet);
            }
            wet = mark;
        }
        assert!((wet - 1.).abs() < 1e-9);
        assert!(hits.len() >= 3);
        for pair in hits.windows(2) {
            assert!(pair[0].place()[0] < pair[1].place()[0]);
            assert!(pair[0].impulse().y > pair[1].impulse().y && pair[1].impulse().y > 0.);
            assert!(pair[0].tick + 1 < pair[1].tick);
        }
        assert!((stones.items[0].centre(1.).y - stones.items[0].extents().y + 1.).abs() < 1e-9);
    }
}
