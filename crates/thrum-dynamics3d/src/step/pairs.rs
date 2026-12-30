//! Which shapes come close enough to touch this tick.
use thrum_core::{profile::Number as N, sim::Crew};
use thrum_sim3d::Vector3;

use super::{
    constraint::{Constraint, Motion},
    groups::Active,
    input::{SPECULATIVE, Settings},
    joints::Apart,
    ranks::Ranks,
    seams::Surface,
    sweep::travel,
};
use crate::{BodyEntry, BodyKind, limbs::kin};

/// How much further than was thought a body may go before its pairs are looked for again. Two
/// bodies that both go this much further are still within the gap that every search allows.
const FURTHER: N = N::literal(0.01);
/// How many bodies look for their pairs in one share of the work.
const LOOKING: usize = 32;

/// What one share of a phase finds, and its scratch.
#[derive(Default)]
pub(super) struct Share {
    pairs: Vec<(usize, usize)>,
    supports: Vec<(usize, usize)>,
    sensor_pairs: Vec<(usize, usize)>,
    pub(super) near: Vec<Surface>,
    pub(super) constraints: Vec<Constraint>,
    /// Pairs tested.
    pub(super) tests: usize,
}

impl Share {
    fn clear(&mut self) {
        self.pairs.clear();
        self.supports.clear();
        self.sensor_pairs.clear();
        self.near.clear();
        self.constraints.clear();
        self.tests = 0;
    }
}

/// Broad-phase candidates and the per-worker scratch shared with exact contact tests.
#[derive(Default)]
pub(super) struct Pairs {
    /// How far each body, by rank, can travel this tick, and once it is solved how far it went.
    margins: Vec<N>,
    /// Whether each body, by rank, went further than it was thought to.
    further: Vec<bool>,
    /// Slots of two dynamic parts that may touch, the lesser first.
    dynamic: Vec<(usize, usize)>,
    /// Slots of a dynamic part and a static or kinematic one that may touch, in that order.
    supports: Vec<(usize, usize)>,
    /// Ranks of a sensor and what it may overlap, the lesser first.
    sensors: Vec<(usize, usize)>,
    /// What each share of the work found, before it is put in order.
    shares: Vec<Share>,
}

impl Pairs {
    pub(super) fn sensors(&self) -> &[(usize, usize)] {
        &self.sensors
    }
    pub(super) fn dynamic(&self) -> &[(usize, usize)] {
        &self.dynamic
    }
    pub(super) fn supports(&self) -> &[(usize, usize)] {
        &self.supports
    }
    pub(super) fn margins(&self) -> &[N] {
        &self.margins
    }
    pub(super) fn lengthen(&mut self, rank: usize, extra: N) {
        self.margins[rank] = self.margins[rank] + extra;
    }

    pub(super) fn order_supports(&mut self, ranked: &Ranks, bodies: &[BodyEntry]) {
        // What moves for certain comes before what stands, so a body pressed between the two
        // stays in front of what stands.
        self.supports.sort_unstable_by_key(|&(part, support)| {
            let rank = ranked.placement().slot_ranks[support];
            let stands = bodies[ranked.order()[rank]].body.kind() == BodyKind::Static;
            (stands, part, support)
        });
    }

    pub(super) fn keep_awake(&mut self, ranked: &Ranks, asleep: &[bool]) {
        // What was only near a sleeper that stays asleep has nothing to solve.
        let slot_ranks = &ranked.placement().slot_ranks;
        let moves = |&(a, b): &(usize, usize)| !asleep[slot_ranks[a]] && !asleep[slot_ranks[b]];
        self.dynamic.retain(moves);
        self.supports.retain(moves);
    }

    /// Keep only the pairs whose bodies no joint holds apart from each other's shapes.
    fn drop_joined(&mut self, ranked: &Ranks, apart: &Apart) {
        if apart.is_empty() {
            return;
        }
        let meets = |a: usize, b: usize| !apart.contains(a, b);
        let of = &ranked.placement().slot_ranks;
        self.dynamic.retain(|&(a, b)| meets(of[a], of[b]));
        self.supports.retain(|&(a, b)| meets(of[a], of[b]));
        self.sensors.retain(|&(a, b)| meets(a, b));
    }

    /// Share out a phase of the work, and leave in `shares` what each share found.
    pub(super) fn share_out(
        &mut self,
        crew: &Crew,
        count: usize,
        run: impl Fn(&Self, usize, &mut Share) + Sync,
    ) -> &[Share] {
        let mut shares = std::mem::take(&mut self.shares);
        if shares.len() < count {
            shares.resize_with(count, Share::default);
        }
        // Those past the last must not keep what an earlier phase found.
        shares[count..].iter_mut().for_each(Share::clear);
        crew.each_mut(&mut shares[..count], 1, |at, share| {
            let [share] = share else {
                unreachable!("a share at a time")
            };
            share.clear();
            run(self, at, share);
        });
        self.shares = shares;
        &self.shares
    }

    /// How far any point of each body can travel this tick, if nothing strikes it.
    pub(super) fn begin(&mut self, active: &Active<'_>, settings: &Settings, bodies: &[BodyEntry]) {
        let ranked = active.ranks;
        self.margins.clear();
        for (rank, &index) in ranked.order().iter().enumerate() {
            let body = &bodies[index].body;
            let moves = active.waves[rank] != 0 && body.kind() != BodyKind::Static;
            self.margins.push(if moves {
                let reach = body.shape().max_reach_from(body.local_centre());
                // A body that its forces slow down still goes as far as it was going.
                let going = body.linear.length() * settings.tick;
                going.max(travel(body, settings, N::ZERO).length())
                    + body.angular.length() * reach * settings.tick
            } else {
                N::ZERO
            });
        }
        self.dynamic.clear();
        self.supports.clear();
        self.sensors.clear();
    }

    /// Find the pairs of every body that began to move in `wave`.
    ///
    /// Two bodies can meet when the gap between them is within both their travels. The one that
    /// travels further finds the pair alone, so it looks past its own travel by the most that
    /// any other body going no further covers. Nobody looks further for a fast body's sake.
    pub(super) fn find_pairs(
        &mut self,
        crew: &Crew,
        active: &Active<'_>,
        apart: &Apart,
        bodies: &[BodyEntry],
        wave: u8,
    ) {
        let ranked = active.ranks;
        let next = self.second_travel();
        self.look(crew, ranked.order().len(), |step, rank, share| {
            if active.waves[rank] != wave {
                return;
            }
            let body = &bodies[ranked.order()[rank]].body;
            let travel = step.margins[rank];
            let widen = travel + travel.min(next) + SPECULATIVE;
            let widen = Vector3::new(widen, widen, widen);
            for slot in ranked.part_range(rank) {
                let (min, max) = ranked.placement().colliders[slot].shape.bounds();
                ranked
                    .index()
                    .visit_bounds(min - widen, max + widen, |found| {
                        let other = ranked.placement().slot_ranks[found as usize];
                        let finds = match active.waves[other] {
                            0 => true,
                            other_wave if other_wave == wave => {
                                travel > step.margins[other]
                                    || (travel == step.margins[other] && rank < other)
                            }
                            // It looked before this body woke, and found it.
                            _ => false,
                        };
                        if other == rank || !finds {
                            return;
                        }
                        if kin(ranked.ids()[rank], ranked.ids()[other]) {
                            return;
                        }
                        let other_body = &bodies[ranked.order()[other]].body;
                        let kinds = [body.kind(), other_body.kind()];
                        if body.sensor || other_body.sensor {
                            if kinds != [BodyKind::Static; 2] {
                                share.sensor_pairs.push((rank.min(other), rank.max(other)));
                            }
                        } else {
                            share.add_pair([slot, found as usize], kinds);
                        }
                    });
            }
        });
        self.dynamic.sort_unstable();
        self.supports.sort_unstable();
        self.sensors.sort_unstable();
        self.sensors.dedup();
        self.drop_joined(ranked, apart);
    }

    /// Find the pairs that a blow or a push in the middle of the tick brought within reach, which
    /// nothing about its start foretold. Leaves in the margins how far each body went.
    pub(super) fn find_missed(
        &mut self,
        crew: &Crew,
        ranked: &Ranks,
        apart: &Apart,
        motions: &[Motion],
        bodies: &[BodyEntry],
    ) {
        self.further.clear();
        for (rank, &index) in ranked.order().iter().enumerate() {
            let body = &bodies[index].body;
            let motion = &motions[rank];
            // The distance between two unit turns is half the angle between them.
            let turned = motion.turn.distance(motion.start_turn) * N::from_i32(2);
            let reach = body.shape().max_reach_from(body.local_centre());
            let went = motion.moved.length() + reach * turned;
            self.further.push(went > self.margins[rank] + FURTHER);
            self.margins[rank] = went;
        }
        if !self.further.contains(&true) {
            return;
        }
        let next = self.second_travel();
        self.look(crew, ranked.order().len(), |step, rank, share| {
            let travel = step.margins[rank];
            let widen = travel + travel.min(next);
            if widen <= N::ZERO {
                return;
            }
            let body = &bodies[ranked.order()[rank]].body;
            let widen = Vector3::new(widen, widen, widen);
            for slot in ranked.part_range(rank) {
                let (min, max) = ranked.placement().colliders[slot].shape.bounds();
                ranked
                    .index()
                    .visit_bounds(min - widen, max + widen, |found| {
                        let other = ranked.placement().slot_ranks[found as usize];
                        let finds = travel > step.margins[other]
                            || (travel == step.margins[other] && rank < other);
                        let other_body = &bodies[ranked.order()[other]].body;
                        if other != rank
                            && finds
                            && (step.further[rank] || step.further[other])
                            && !(body.sensor || other_body.sensor)
                            && !kin(ranked.ids()[rank], ranked.ids()[other])
                        {
                            let kinds = [body.kind(), other_body.kind()];
                            share.add_pair([slot, found as usize], kinds);
                        }
                    });
            }
        });
        for found in [&mut self.dynamic, &mut self.supports] {
            found.sort_unstable();
            found.dedup();
        }
        self.drop_joined(ranked, apart);
    }

    /// Let every body, by rank, look for its pairs, and add what they find to those there are, in no
    /// order that counts.
    fn look(&mut self, crew: &Crew, count: usize, find: impl Fn(&Self, usize, &mut Share) + Sync) {
        self.share_out(crew, count.div_ceil(LOOKING), |step, at, share| {
            for rank in at * LOOKING..count.min((at + 1) * LOOKING) {
                find(step, rank, share);
            }
        });
        for share in &mut self.shares {
            self.dynamic.append(&mut share.pairs);
            self.supports.append(&mut share.supports);
            self.sensors.append(&mut share.sensor_pairs);
        }
    }

    /// The most that any body but the one that travels furthest covers.
    fn second_travel(&self) -> N {
        let (mut most, mut next) = (N::ZERO, N::ZERO);
        for &travel in &self.margins {
            next = next.max(travel.min(most));
            most = most.max(travel);
        }
        next
    }
}

impl Share {
    /// Keep a pair of parts, each with the kind of its body, if a contact between them moves either.
    fn add_pair(&mut self, [slot, found]: [usize; 2], kinds: [BodyKind; 2]) {
        match kinds {
            [BodyKind::Dynamic, BodyKind::Dynamic] => {
                self.pairs.push((slot.min(found), slot.max(found)));
            }
            [BodyKind::Dynamic, _] => self.supports.push((slot, found)),
            [_, BodyKind::Dynamic] => self.supports.push((found, slot)),
            _ => {}
        }
    }
}
