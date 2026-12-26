//! Contacts solved four at a time, to the bit as if one by one.
//!
//! Contacts are solved in the order of their identities, each on what those before it left of its
//! bodies' velocities. Two that push no body in common cannot tell which of them went first. So each
//! contact is given a stage, the first after those of the earlier contacts that push one of its
//! bodies, and the contacts of a stage are solved side by side, by as many threads as there are. The
//! order comes from the world alone, and what it gives is what the plain order gives.
#![expect(
    clippy::inline_always,
    reason = "what works on registers must not be called, or they go through memory"
)]

use std::ops::{Add, Mul, Range, Sub};

use thrum_core::{
    profile::{Four, Mask, Number as N},
    sim::{Apart, Crew},
};
use thrum_sim3d::Vector3;

use super::solver::{Constraint, Motion, PUSH_OUT, Point, Rates, Row, Soft, four as beside};

/// Four vectors.
#[derive(Clone, Copy, Default)]
struct Three {
    x: Four,
    y: Four,
    z: Four,
}

impl Three {
    /// Four vectors and four numbers, from each vector with its number beside it.
    #[inline(always)]
    fn beside(four: [Four; 4]) -> (Self, Four) {
        let [x, y, z, more] = Four::turned(four);
        (Self { x, y, z }, more)
    }

    fn at(&self, lane: usize) -> Vector3 {
        let [x, y, z] = [self.x, self.y, self.z].map(|four| four.parts()[lane]);
        Vector3::new(x, y, z)
    }

    #[inline(always)]
    fn dot(self, other: Self) -> Four {
        (self.x * other.x + self.y * other.y) + self.z * other.z
    }

    #[inline(always)]
    fn cross(self, other: Self) -> Self {
        Self {
            x: self.y * other.z - self.z * other.y,
            y: self.z * other.x - self.x * other.z,
            z: self.x * other.y - self.y * other.x,
        }
    }

    #[inline(always)]
    fn unit(self) -> Self {
        let length = self.dot(self).sqrt();
        Self {
            x: self.x / length,
            y: self.y / length,
            z: self.z / length,
        }
    }

    #[inline(always)]
    fn pick(mask: Mask, yes: Self, no: Self) -> Self {
        Self {
            x: mask.pick(yes.x, no.x),
            y: mask.pick(yes.y, no.y),
            z: mask.pick(yes.z, no.z),
        }
    }
}

impl Add for Three {
    type Output = Self;
    #[inline(always)]
    fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
            z: self.z + other.z,
        }
    }
}

impl Sub for Three {
    type Output = Self;
    #[inline(always)]
    fn sub(self, other: Self) -> Self {
        Self {
            x: self.x - other.x,
            y: self.y - other.y,
            z: self.z - other.z,
        }
    }
}

impl Mul<Four> for Three {
    type Output = Self;
    #[inline(always)]
    fn mul(self, by: Four) -> Self {
        Self {
            x: self.x * by,
            y: self.y * by,
            z: self.z * by,
        }
    }
}

/// How many batches one thread takes at a time. A stage of fewer than twice as many is solved by the
/// thread that has it.
const TOGETHER: usize = 6;

/// How fast the bodies on one side of four contacts go, with what lies beside that in a [`Motion`].
#[derive(Clone, Copy)]
struct Going {
    linear: Three,
    inverse_mass: Four,
    angular: Three,
    beside: Four,
}

/// The bodies on one side of four contacts, by rank. Where there is no contact it is the level's.
#[derive(Clone, Copy, Default)]
struct Side([u32; 4]);

impl Side {
    #[inline(always)]
    fn each<'a>(&self, motions: &'a [Motion]) -> [&'a Motion; 4] {
        self.0.map(|rank| &motions[rank as usize])
    }

    /// What each body has now, while other batches of the stage are solved.
    #[inline(always)]
    fn each_now<T>(&self, motions: &Apart<'_, Motion>, read: impl Fn(&Motion) -> T) -> [T; 4] {
        self.0.map(|rank| {
            // SAFETY: a batch changes only the bodies that its contacts push. No other batch of its stage
            // has a contact that pushes one of them, and what nothing pushes nobody changes.
            #[expect(unsafe_code, reason = "read a body while other batches change others")]
            let motion = unsafe { motions.item(rank as usize) };
            read(motion)
        })
    }

    #[inline(always)]
    fn going(&self, motions: &Apart<'_, Motion>) -> Going {
        let four = self.each_now(motions, Motion::velocities);
        let (linear, inverse_mass) = Three::beside(four.map(|[linear, _]| linear));
        let (angular, beside) = Three::beside(four.map(|[_, angular]| angular));
        Going {
            linear,
            inverse_mass,
            angular,
            beside,
        }
    }

    /// Give the bodies that contacts push their velocities.
    #[inline(always)]
    fn write(&self, pushed: [bool; 4], going: &Going, motions: &Apart<'_, Motion>) {
        let Going {
            linear,
            inverse_mass,
            angular,
            beside,
        } = going;
        let linear = Four::turned([linear.x, linear.y, linear.z, *inverse_mass]);
        let angular = Four::turned([angular.x, angular.y, angular.z, *beside]);
        for lane in 0..4 {
            if pushed[lane] {
                let rank = self.0[lane] as usize;
                // SAFETY: this batch pushes the body. Any contact of a body that can be pushed pushes it,
                // so no other batch of the stage has one with it.
                #[expect(unsafe_code, reason = "change one body among others")]
                let motion = unsafe { motions.item_mut(rank) };
                motion.set_velocities([linear[lane], angular[lane]]);
            }
        }
    }

    /// How far the bodies have moved, and where points held in their own axes have come to from
    /// their middles.
    #[inline(always)]
    fn poses(&self, motions: &Apart<'_, Motion>) -> (Three, Pose) {
        let four = self.each_now(motions, Motion::pose);
        let (moved, _) = Three::beside(four.map(|[moved, _]| moved));
        let [w, x, y, z] = Four::turned(four.map(|[_, turn]| turn));
        let axis = Three { x, y, z };
        (moved, Pose { w, axis })
    }
}

/// Four turns.
struct Pose {
    w: Four,
    axis: Three,
}

impl Pose {
    /// As [`crate::Turn::rotate`].
    #[inline(always)]
    fn rotate(&self, points: Three) -> Three {
        let twice = self.axis.cross(points) * Four::all(N::from_i32(2));
        points + twice * self.w + self.axis.cross(twice)
    }
}

/// One direction at one point of four contacts, as [`Row`] is for one contact.
#[derive(Clone, Copy, Default)]
struct WideRow {
    arms: [Three; 2],
    spins: [Three; 2],
    mass: Four,
}

/// One point of four contacts.
#[derive(Clone, Copy, Default)]
struct WidePoint {
    /// Which of the contacts have it.
    present: Mask,
    /// The contact point in each side's own axes, from its centre of mass.
    anchors: [Three; 2],
    base_separation: Four,
    /// Along the normal, then along the two tangents.
    rows: [WideRow; 3],
    /// What each row pushes with.
    pushes: [Four; 3],
    /// The most that it pushed with in one go, and all that it pushed in the tick.
    most: Four,
    total: Four,
}

/// Four contacts that push no body in common, or fewer.
#[derive(Clone, Copy, Default)]
struct Batch {
    /// The most points that any of them has.
    count: usize,
    /// Whether all four are there and alike: as many points each, a body to push on the first side
    /// each, and on the second all or none.
    alike: bool,
    sides: [Side; 2],
    /// Which bodies on each side a contact pushes.
    is_pushed: [[bool; 4]; 2],
    pushed: [Mask; 2],
    /// The normal and the two tangents.
    axes: [Three; 3],
    friction: Four,
    held_back: [Four; 2],
    /// Which have something to hold back along either tangent.
    holds_back: [Mask; 2],
    bias_rate: Four,
    mass_scale: Four,
    impulse_scale: Four,
    /// Which go over their points twice.
    twice: Mask,
    points: [WidePoint; 4],
}

impl Batch {
    /// Take these contacts, four or fewer.
    fn fill(
        &mut self,
        contacts: &[u32],
        constraints: &[Constraint],
        motions: &[Motion],
        [moving, fixed]: [Soft; 2],
    ) {
        let of = |lane: usize| contacts.get(lane).map(|&at| &constraints[at as usize]);
        let four = [0, 1, 2, 3].map(of);
        let level = u32::try_from(motions.len() - 1).expect("ranks fit u32");
        let ranks = four.map(|contact| {
            contact.map_or([level; 2], |contact| {
                let (a, b) = contact.ranks();
                [a, b].map(|rank| u32::try_from(rank).expect("ranks fit u32"))
            })
        });
        self.sides = [0, 1].map(|side| Side(ranks.map(|ranks| ranks[side])));
        self.is_pushed = self
            .sides
            .map(|side| side.each(motions).map(Motion::is_pushed));
        let is_pushed = &self.is_pushed;
        self.pushed = is_pushed.map(Mask::new);
        let counts = four.map(|contact| contact.map_or(0, |contact| contact.points().len()));
        self.count = counts.into_iter().max().unwrap_or(0);
        self.alike = counts.iter().all(|&own| own == self.count)
            && is_pushed[0] == [true; 4]
            && is_pushed[1].iter().all(|&pushed| pushed == is_pushed[1][0]);
        self.twice = Mask::new(
            four.map(|contact| contact.is_some_and(|it| it.fresh && it.points().len() > 1)),
        );
        let soft = [0, 1, 2, 3].map(|lane| {
            let both = is_pushed[0][lane] && is_pushed[1][lane];
            if both { moving } else { fixed }
        });
        self.bias_rate = Four::new(soft.map(|soft| soft.bias_rate));
        self.mass_scale = Four::new(soft.map(|soft| soft.mass_scale));
        self.impulse_scale = Four::new(soft.map(|soft| soft.impulse_scale));
        let (normal, friction) = Three::beside(four.map(|contact| {
            contact.map_or(beside(Vector3::AXES[1], N::ZERO), |contact| {
                beside(contact.normal, contact.friction())
            })
        }));
        self.axes = with_tangents(normal);
        self.friction = friction;
        for (along, (held_back, holds_back)) in self
            .held_back
            .iter_mut()
            .zip(&mut self.holds_back)
            .enumerate()
        {
            let by = four.map(|contact| contact.map_or(N::ZERO, |it| it.held_back[along]));
            *held_back = Four::new(by);
            *holds_back = Mask::new(by.map(|by| by != N::ZERO));
        }
        for (at, point) in self.points.iter_mut().enumerate().take(self.count) {
            let found = four.map(|contact| contact.and_then(|contact| contact.points().get(at)));
            point.present = Mask::new(found.map(|point| point.is_some()));
            let found = found.map(|point| point.map_or([Four::ZERO; 4], Point::fours));
            let [first, second, third, fourth] =
                [0, 1, 2, 3].map(|part| Three::beside(found.map(|parts| parts[part])));
            point.anchors = [third.0, fourth.0];
            point.base_separation = first.1;
            point.pushes = [second.1, third.1, fourth.1];
            (point.most, point.total) = (Four::ZERO, Four::ZERO);
            for (row, &axis) in point.rows.iter_mut().zip(&self.axes) {
                row.arms = [first.0.cross(axis), second.0.cross(axis)];
            }
        }
        self.weigh(motions);
    }

    /// Work out what a push along each row gives, for how the bodies resist it.
    fn weigh(&mut self, motions: &[Motion]) {
        let resists = self.sides.map(|side| {
            let four = side.each(motions);
            let inertia = four.map(|motion| motion.inverse_inertia);
            let first = inertia.map(|i| Four::new([i.xx, i.xy, i.xz, i.yy]));
            let [xx, xy, xz, yy] = Four::turned(first);
            let second = [0, 1, 2, 3].map(|at| {
                Four::new([
                    inertia[at].yz,
                    inertia[at].zz,
                    four[at].inverse_mass,
                    N::ZERO,
                ])
            });
            let [yz, zz, inverse_mass, _] = Four::turned(second);
            let lines = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
            (lines.map(|[x, y, z]| Three { x, y, z }), inverse_mass)
        });
        let [(_, first), (_, second)] = resists;
        for point in &mut self.points[..self.count] {
            for row in &mut point.rows {
                for ((spin, &arm), (lines, _)) in row.spins.iter_mut().zip(&row.arms).zip(&resists)
                {
                    let [x, y, z] = lines.map(|line| line.dot(arm));
                    *spin = Three { x, y, z };
                }
                let give =
                    first + second + row.spins[0].dot(row.arms[0]) + row.spins[1].dot(row.arms[1]);
                let mass = Four::all(N::ONE) / give;
                row.mass = give.above(Four::ZERO).pick(mass, Four::ZERO);
            }
        }
    }

    /// The speed at which the pairs part along a row.
    #[inline(always)]
    fn speed(axis: Three, row: &WideRow, [a, b]: &[Going; 2]) -> Four {
        axis.dot(b.linear - a.linear) + row.arms[1].dot(b.angular) - row.arms[0].dot(a.angular)
    }

    /// Push the pairs apart along a row. `ALIKE` is what the batch says of itself, and `present`
    /// which contacts have this point if it does not.
    #[inline(always)]
    fn push<const ALIKE: bool>(
        &self,
        (axis, row): (Three, &WideRow),
        push: Four,
        present: Mask,
        [a, b]: &mut [Going; 2],
    ) {
        let linear = a.linear - axis * (push * a.inverse_mass);
        let angular = a.angular - row.spins[0] * push;
        if ALIKE {
            (a.linear, a.angular) = (linear, angular);
        } else {
            let mask = present & self.pushed[0];
            a.linear = Three::pick(mask, linear, a.linear);
            a.angular = Three::pick(mask, angular, a.angular);
        }
        // Even where the four are alike, a floor under them must not turn a zero's sign.
        let linear = b.linear + axis * (push * b.inverse_mass);
        let angular = b.angular + row.spins[1] * push;
        let mask = if ALIKE {
            self.pushed[1]
        } else {
            present & self.pushed[1]
        };
        b.linear = Three::pick(mask, linear, b.linear);
        b.angular = Three::pick(mask, angular, b.angular);
    }

    #[inline(always)]
    fn write(&self, going: &[Going; 2], motions: &Apart<'_, Motion>) {
        for ((side, pushed), going) in self.sides.iter().zip(self.is_pushed).zip(going) {
            if pushed.contains(&true) {
                side.write(pushed, going, motions);
            }
        }
    }

    fn warm_start<const ALIKE: bool>(&self, motions: &Apart<'_, Motion>) {
        let mut going = self.sides.map(|side| side.going(motions));
        for point in &self.points[..self.count] {
            for ((&axis, row), &push) in self.axes.iter().zip(&point.rows).zip(&point.pushes) {
                self.push::<ALIKE>((axis, row), push, point.present, &mut going);
            }
        }
        self.write(&going, motions);
    }

    /// The velocity that closes the gap at each point or parts its overlap, and how softly: what
    /// to add to the speed, and what to scale the change and the push so far with.
    #[inline(always)]
    fn aims(&self, motions: &Apart<'_, Motion>, rates: &Rates, bias: bool) -> [[Four; 3]; 4] {
        let one = Four::all(N::ONE);
        let mut aims = [[Four::ZERO, one, Four::ZERO]; 4];
        let [(moved, first), (moved_second, second)] = self.sides.map(|side| side.poses(motions));
        let moved = moved_second - moved;
        for (aim, point) in aims.iter_mut().zip(&self.points[..self.count]) {
            let along = first.rotate(point.anchors[0]);
            let across = second.rotate(point.anchors[1]);
            let separation = (moved + (across - along)).dot(self.axes[0]) + point.base_separation;
            let apart = separation.above(Four::ZERO);
            let closes = separation * Four::all(rates.inverse_h);
            if bias {
                let parts = (self.bias_rate * separation).max(Four::all(-PUSH_OUT));
                *aim = [
                    apart.pick(closes, parts),
                    apart.pick(one, self.mass_scale),
                    apart.pick(Four::ZERO, self.impulse_scale),
                ];
            } else {
                aim[0] = apart.pick(closes, Four::ZERO);
            }
        }
        aims
    }

    /// Solve the contacts once. `reverse` alternates the order of their points from one sub-step to
    /// the next, so a box on several points does not lean toward the first.
    fn solve<const ALIKE: bool>(
        &mut self,
        motions: &Apart<'_, Motion>,
        rates: &Rates,
        bias: bool,
        reverse: bool,
    ) {
        let count = self.count;
        let aims = self.aims(motions, rates, bias);
        let mut going = self.sides.map(|side| side.going(motions));
        let slot = |at: usize, reverse: bool| if reverse { count - 1 - at } else { at };
        for at in 0..count {
            let at = slot(at, reverse);
            self.press::<ALIKE>(at, aims[at], self.points[at].present, &mut going);
        }
        // The points of a face that has just landed share the blow evenly only after a second
        // pass. In a resting contact they start from their shares.
        if self.twice.any() {
            for at in 0..count {
                let at = slot(at, !reverse);
                let again = self.points[at].present & self.twice;
                self.press::<false>(at, aims[at], again, &mut going);
            }
        }
        for at in 0..count {
            self.rub::<ALIKE>(slot(at, reverse), &mut going);
        }
        self.write(&going, motions);
        if !bias {
            for point in &mut self.points[..count] {
                point.total = point.total + point.pushes[0];
            }
        }
    }

    /// Solve one point of those contacts that have it along the normal.
    #[inline(always)]
    fn press<const ALIKE: bool>(
        &mut self,
        at: usize,
        [bias, mass_scale, impulse_scale]: [Four; 3],
        present: Mask,
        going: &mut [Going; 2],
    ) {
        let point = &self.points[at];
        let (axis, row, was) = (self.axes[0], &point.rows[0], point.pushes[0]);
        let speed = Self::speed(axis, row, going);
        let change = -(row.mass * mass_scale * (speed + bias)) - impulse_scale * was;
        let total = (was + change).max(Four::ZERO);
        let applied = total - was;
        let most = point.most.max(applied);
        self.push::<ALIKE>((axis, row), applied, present, going);
        let point = &mut self.points[at];
        if ALIKE {
            (point.pushes[0], point.most) = (total, most);
        } else {
            point.pushes[0] = present.pick(total, was);
            point.most = present.pick(most, point.most);
        }
    }

    /// Solve the friction at one point of the contacts.
    #[inline(always)]
    fn rub<const ALIKE: bool>(&mut self, at: usize, going: &mut [Going; 2]) {
        let point = &self.points[at];
        let limit = self.friction * point.pushes[0];
        let was = [point.pushes[1], point.pushes[2]];
        let mut now = [0, 1].map(|i| {
            let row = &point.rows[1 + i];
            let speed = Self::speed(self.axes[1 + i], row, going);
            let speed = self.holds_back[i].pick(speed + self.held_back[i], speed);
            was[i] - row.mass * speed
        });
        // A cone, so that friction is the same whichever way the tangents lie.
        let square = now[0] * now[0] + now[1] * now[1];
        let slides = square.above(limit * limit);
        if slides.any() {
            let share = limit / square.sqrt();
            now = now.map(|along| slides.pick(along * share, along));
        }
        for i in 0..2 {
            let row = (self.axes[1 + i], &point.rows[1 + i]);
            self.push::<ALIKE>(row, now[i] - was[i], point.present, going);
        }
        let present = point.present;
        for (push, now) in self.points[at].pushes[1..].iter_mut().zip(now) {
            *push = if ALIKE { now } else { present.pick(now, *push) };
        }
    }

    /// One of its contacts' rows along the normal.
    fn row(&self, lane: usize, point: usize) -> Row {
        let row = &self.points[point].rows[0];
        Row::from_parts(
            self.axes[0].at(lane),
            row.arms.map(|arm| arm.at(lane)),
            row.spins.map(|spin| spin.at(lane)),
            row.mass.parts()[lane],
        )
    }
}

/// Three axes at right angles, the first of them the normal, as [`super::solver::tangents`] gives
/// the other two.
#[inline(always)]
fn with_tangents(normal: Three) -> [Three; 3] {
    let one = Four::all(N::ONE);
    let clear = Four::all(N::literal(0.9)).above(normal.x.abs());
    let pick = Three {
        x: clear.pick(one, Four::ZERO),
        y: clear.pick(Four::ZERO, one),
        z: Four::ZERO,
    };
    let first = normal.cross(pick).unit();
    [normal, first, normal.cross(first).unit()]
}

/// Every contact of a tick in its stage, four to a batch.
#[derive(Default)]
pub(super) struct Wide {
    /// The batches of every tick so far. This one's are the first of them, up to the end of its last
    /// stage.
    batches: Vec<Batch>,
    /// The batches of each stage.
    stages: Vec<Range<usize>>,
    /// The contacts of each of this tick's batches, among the sorted ones.
    fours: Vec<Range<usize>>,
    /// Where each contact is: its batch and its place in that.
    places: Vec<(u32, u8)>,
    /// The last stage that pushes each body, by rank, counted from one.
    last: Vec<u32>,
    /// The stage of each contact, and the contacts by stage and by how many points they have.
    stage_of: Vec<u32>,
    sorted: Vec<u32>,
    starts: Vec<u32>,
}

impl Wide {
    /// Take the contacts of a tick, in the order in which they are to be solved.
    pub(super) fn fill(
        &mut self,
        crew: &Crew,
        constraints: &[Constraint],
        motions: &[Motion],
        rates: &Rates,
    ) {
        self.sort(constraints, motions);
        self.stages.clear();
        self.fours.clear();
        self.places.clear();
        self.places.resize(constraints.len(), (0, 0));
        for stage in self.starts.windows(5).step_by(4) {
            let first = self.fours.len();
            let contacts = stage[0] as usize..stage[4] as usize;
            for from in contacts.clone().step_by(4) {
                let four = from..contacts.end.min(from + 4);
                let place = u32::try_from(self.fours.len()).expect("batches fit u32");
                for (lane, &contact) in (0..).zip(&self.sorted[four.clone()]) {
                    self.places[contact as usize] = (place, lane);
                }
                self.fours.push(four);
            }
            self.stages.push(first..self.fours.len());
        }
        let count = self.fours.len();
        if self.batches.len() < count {
            self.batches.resize_with(count, Batch::default);
        }
        debug_assert!(self.stages_are_apart(constraints, motions));
        let softs = [rates.moving, rates.fixed];
        let (fours, sorted) = (&self.fours, &self.sorted);
        crew.each_mut(&mut self.batches[..count], TOGETHER, |first, batches| {
            for (batch, four) in batches.iter_mut().zip(&fours[first..]) {
                batch.fill(&sorted[four.clone()], constraints, motions, softs);
            }
        });
    }

    /// Give each contact its stage, and sort them by it, those with the most points first.
    fn sort(&mut self, constraints: &[Constraint], motions: &[Motion]) {
        self.last.clear();
        self.last.resize(motions.len(), 0);
        self.stage_of.clear();
        let mut stages = 0;
        for contact in constraints {
            let (a, b) = contact.ranks();
            let pushed = [a, b].map(|rank| motions[rank].is_pushed());
            let after = |rank: usize, pushed: bool| if pushed { self.last[rank] } else { 0 };
            let stage = after(a, pushed[0]).max(after(b, pushed[1])) + 1;
            for (rank, pushed) in [a, b].into_iter().zip(pushed) {
                if pushed {
                    self.last[rank] = stage;
                }
            }
            stages = stages.max(stage);
            self.stage_of.push(stage - 1);
        }
        let bin = |stage: u32, contact: &Constraint| {
            stage as usize * 4 + (4 - contact.points().len().clamp(1, 4))
        };
        self.starts.clear();
        self.starts.resize(stages as usize * 4 + 1, 0);
        for (&stage, contact) in self.stage_of.iter().zip(constraints) {
            self.starts[bin(stage, contact) + 1] += 1;
        }
        for at in 1..self.starts.len() {
            self.starts[at] += self.starts[at - 1];
        }
        self.sorted.clear();
        self.sorted.resize(constraints.len(), 0);
        for ((at, &stage), contact) in (0..).zip(&self.stage_of).zip(constraints) {
            let next = &mut self.starts[bin(stage, contact)];
            self.sorted[*next as usize] = at;
            *next += 1;
        }
        // Each start has gone on to the next one's.
        self.starts.rotate_right(1);
        if let Some(first) = self.starts.first_mut() {
            *first = 0;
        }
    }

    /// Whether no two contacts of a stage push one body, which lets several threads solve a stage.
    fn stages_are_apart(&self, constraints: &[Constraint], motions: &[Motion]) -> bool {
        self.stages.iter().all(|stage| {
            let contacts = self.fours[stage.clone()].iter().cloned().flatten();
            let ranks = contacts.map(|at| constraints[self.sorted[at] as usize].ranks());
            let mut pushed: Vec<_> = ranks.flat_map(|(a, b)| [a, b]).collect();
            pushed.retain(|&rank| motions[rank].is_pushed());
            pushed.sort_unstable();
            pushed.windows(2).all(|two| two[0] != two[1])
        })
    }

    /// Run every batch once, stage after stage.
    fn each_batch(
        &mut self,
        crew: &Crew,
        motions: &mut [Motion],
        run: impl Fn(&mut Batch, &Apart<'_, Motion>) + Sync,
    ) {
        let motions = Apart::new(motions);
        let run = |batches: &mut [Batch]| batches.iter_mut().for_each(|batch| run(batch, &motions));
        for stage in &self.stages {
            let batches = &mut self.batches[stage.clone()];
            if batches.len() < 2 * TOGETHER {
                run(batches);
            } else {
                crew.each_mut(batches, TOGETHER, |_, batches| run(batches));
            }
        }
    }

    pub(super) fn warm_start(&mut self, crew: &Crew, motions: &mut [Motion]) {
        self.each_batch(crew, motions, |batch, motions| {
            if batch.alike {
                batch.warm_start::<true>(motions);
            } else {
                batch.warm_start::<false>(motions);
            }
        });
    }

    pub(super) fn solve(
        &mut self,
        crew: &Crew,
        motions: &mut [Motion],
        rates: &Rates,
        bias: bool,
        reverse: bool,
    ) {
        self.each_batch(crew, motions, |batch, motions| {
            if batch.alike {
                batch.solve::<true>(motions, rates, bias, reverse);
            } else {
                batch.solve::<false>(motions, rates, bias, reverse);
            }
        });
    }

    /// How hard a point of a contact presses now.
    pub(super) fn press(&self, contact: usize, point: usize) -> N {
        let (batch, lane) = self.places[contact];
        self.batches[batch as usize].points[point].pushes[0].parts()[usize::from(lane)]
    }

    /// Write the rows of every contact of a joined body again, for how its bodies now resist turning.
    /// `joined` says which bodies are, by rank.
    pub(super) fn brace(&mut self, joined: &[bool], motions: &[Motion]) {
        for batch in &mut self.batches[..self.fours.len()] {
            let mut ranks = batch.sides.iter().flat_map(|side| side.0);
            if ranks.any(|rank| joined[rank as usize]) {
                batch.weigh(motions);
            }
        }
    }

    /// Give every contact what its points did, and bounce those that bounce, in their order.
    pub(super) fn finish(
        &self,
        crew: &Crew,
        constraints: &mut [Constraint],
        motions: &mut [Motion],
    ) {
        let places = &self.places;
        crew.each_mut(constraints, 16 * TOGETHER, |first, constraints| {
            for (contact, &(batch, lane)) in constraints.iter_mut().zip(&places[first..]) {
                let (batch, lane) = (&self.batches[batch as usize], usize::from(lane));
                for (point, wide) in contact.points_mut().iter_mut().zip(&batch.points) {
                    let [normal, first, second] = wide.pushes.map(|push| push.parts()[lane]);
                    point.normal_impulse = normal;
                    point.tangent_impulse = [first, second];
                    point.total_impulse = wide.total.parts()[lane];
                }
            }
        });
        for (contact, &(batch, lane)) in constraints.iter_mut().zip(places) {
            let (batch, lane) = (&self.batches[batch as usize], usize::from(lane));
            contact.bounce(motions, |point| {
                (
                    batch.points[point].most.parts()[lane],
                    batch.row(lane, point),
                )
            });
        }
    }
}
