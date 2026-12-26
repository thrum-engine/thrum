//! Which shapes come close enough to touch this tick.
use thrum_core::{profile::Number as N, sim::Crew};
use thrum_sim3d::Vector3;

use super::{BodyEntry, BodyStep, SPECULATIVE, Settings, Share, fast::travel};
use crate::{BodyKind, limbs::kin};

/// How much further than was thought a body may go before its pairs are looked for again. Two
/// bodies that both go this much further are still within the gap that every search allows.
const FURTHER: N = N::literal(0.01);
/// How many bodies look for their pairs in one share of the work.
const LOOKING: usize = 32;

impl BodyStep {
    /// How far any point of each body can travel this tick, if nothing strikes it.
    pub(super) fn measure_travel(&mut self, settings: &Settings, bodies: &[BodyEntry]) {
        self.margins.clear();
        for (rank, &index) in self.order.iter().enumerate() {
            let body = &bodies[index].body;
            let moves = self.waves[rank] != 0 && body.kind() != BodyKind::Static;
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
    }

    /// Find the pairs of every body that began to move in `wave`.
    ///
    /// Two bodies can meet when the gap between them is within both their travels. The one that
    /// travels further finds the pair alone, so it looks past its own travel by the most that
    /// any other body going no further covers. Nobody looks further for a fast body's sake.
    pub(super) fn find_pairs(&mut self, crew: &Crew, bodies: &[BodyEntry], wave: u8) {
        let next = self.second_travel();
        self.look(crew, |step, rank, share| {
            if step.waves[rank] != wave {
                return;
            }
            let body = &bodies[step.order[rank]].body;
            let travel = step.margins[rank];
            let widen = travel + travel.min(next) + SPECULATIVE;
            let widen = Vector3::new(widen, widen, widen);
            for slot in step.part_range(rank) {
                let (min, max) = step.placement.colliders[slot].shape.bounds();
                step.index.visit_bounds(min - widen, max + widen, |found| {
                    let other = step.placement.slot_ranks[found as usize];
                    let finds = match step.waves[other] {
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
                    if kin(step.ids[rank], step.ids[other]) {
                        return;
                    }
                    let other_body = &bodies[step.order[other]].body;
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
        self.pairs.sort_unstable();
        self.supports.sort_unstable();
        self.sensor_pairs.sort_unstable();
        self.sensor_pairs.dedup();
        self.drop_joined();
    }

    /// Find the pairs that a blow or a push in the middle of the tick brought within reach, which
    /// nothing about its start foretold. Leaves in the margins how far each body went.
    pub(super) fn find_missed(&mut self, crew: &Crew, bodies: &[BodyEntry]) {
        self.further.clear();
        for (rank, &index) in self.order.iter().enumerate() {
            let body = &bodies[index].body;
            let motion = &self.motions[rank];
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
        self.look(crew, |step, rank, share| {
            let travel = step.margins[rank];
            let widen = travel + travel.min(next);
            if widen <= N::ZERO {
                return;
            }
            let body = &bodies[step.order[rank]].body;
            let widen = Vector3::new(widen, widen, widen);
            for slot in step.part_range(rank) {
                let (min, max) = step.placement.colliders[slot].shape.bounds();
                step.index.visit_bounds(min - widen, max + widen, |found| {
                    let other = step.placement.slot_ranks[found as usize];
                    let finds = travel > step.margins[other]
                        || (travel == step.margins[other] && rank < other);
                    let other_body = &bodies[step.order[other]].body;
                    if other != rank
                        && finds
                        && (step.further[rank] || step.further[other])
                        && !(body.sensor || other_body.sensor)
                        && !kin(step.ids[rank], step.ids[other])
                    {
                        let kinds = [body.kind(), other_body.kind()];
                        share.add_pair([slot, found as usize], kinds);
                    }
                });
            }
        });
        for found in [&mut self.pairs, &mut self.supports] {
            found.sort_unstable();
            found.dedup();
        }
        self.drop_joined();
    }

    /// Let every body, by rank, look for its pairs, and add what they find to those there are, in no
    /// order that counts.
    fn look(&mut self, crew: &Crew, find: impl Fn(&Self, usize, &mut Share) + Sync) {
        let count = self.order.len();
        self.share_out(crew, count.div_ceil(LOOKING), |step, at, share| {
            for rank in at * LOOKING..count.min((at + 1) * LOOKING) {
                find(step, rank, share);
            }
        });
        for share in &mut self.shares {
            self.pairs.append(&mut share.pairs);
            self.supports.append(&mut share.supports);
            self.sensor_pairs.append(&mut share.sensor_pairs);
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
