use std::{
    any::TypeId,
    collections::{HashMap, VecDeque, hash_map::Entry},
    sync::Arc,
};

use super::told::Told;
use crate::{
    Entity, Player,
    frame::events::{Answer, at_the_end, moment_of, moments},
    runtime::{EmissionRange as Range, EventBuffers},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Emission {
    tick: u64,
    player: Player,
    invocation: usize,
    kind: TypeId,
    ordinal: usize,
}

impl Range {
    fn key(&self, tick: u64, index: usize) -> Emission {
        Emission {
            tick,
            player: self.player,
            invocation: self.invocation,
            kind: self.kind,
            ordinal: index - self.start,
        }
    }
}

/// What one tick of a world played ahead has for the screen to hear of.
pub(crate) struct Happened {
    pub(crate) tick: u64,
    /// The match itself says so.
    pub(crate) confirmed: bool,
    pub(crate) events: EventBuffers,
    /// The stable identity of each control emission survives a mode change.
    pub(crate) ranges: Vec<Range>,
    /// The events that answer a press, which the screen reads at once.
    pub(crate) answered: Vec<Answer>,
    /// How many of each type, at the head of its buffer, are not for this scene's screen.
    pub(crate) skip: Vec<(TypeId, usize)>,
    /// What went to another place at once.
    pub(crate) cuts: Vec<Entity>,
}

impl Happened {
    pub(crate) fn is_for(&self, kind: TypeId, index: usize) -> bool {
        !(self.skip.iter()).any(|&(skipped, count)| skipped == kind && index < count)
    }
}

pub(super) struct Batch {
    pub(super) tick: u64,
    pub(super) events: EventBuffers,
    pub(super) ranges: Vec<Range>,
    /// The events that answer a press, which the screen reads at once.
    pub(super) answers: Vec<Answer>,
}

/// The most batches kept for a screen that draws nothing.
const UNDRAWN: usize = 64;

/// One branch, whether predicted by a single controller or the whole world.
/// A pending moment can be withdrawn on rollback. A delivered control
/// keeps its key until the host confirms it.
#[derive(Default)]
pub(crate) struct FeedbackLedger {
    controls: HashMap<Emission, Option<u64>>,
    pub(crate) effects: Told,
}

fn control(ranges: &[Range], tick: u64, kind: TypeId, index: usize) -> Option<Emission> {
    ranges
        .iter()
        .find(|entry| entry.kind == kind && (entry.start..entry.end).contains(&index))
        .map(|entry| entry.key(tick, index))
}

impl FeedbackLedger {
    fn first(&mut self, emission: Emission, moment: u64) -> bool {
        if let Entry::Vacant(slot) = self.controls.entry(emission) {
            slot.insert(Some(moment));
            true
        } else {
            false
        }
    }

    /// Controls are identified by player, invocation and ordinal in either
    /// predictor. Incidental effects can instead move slightly on replay.
    pub(crate) fn announce(
        &mut self,
        happened: &Happened,
        position: (TypeId, usize),
        moment: u64,
        near: u64,
        who: &dyn Fn(Entity) -> u128,
    ) -> bool {
        let (kind, index) = position;
        if let Some(key) = control(&happened.ranges, happened.tick, kind, index) {
            return self.first(key, moment);
        }
        self.effects.tell(
            (happened.tick, moment),
            kind,
            happened.events.mark(kind, index, who),
            near,
        )
    }

    fn reached(&mut self, moment: u64) {
        for pending in self.controls.values_mut() {
            if pending.is_some_and(|at| at <= moment) {
                *pending = None;
            }
        }
    }

    fn play_again(&mut self, after: u64, reached: u64) {
        self.controls
            .retain(|entry, pending| entry.tick <= after || pending.is_none());
        self.effects.play_again(after, reached);
    }

    fn confirm(&mut self, tick: u64) {
        self.controls.retain(|entry, _| entry.tick > tick);
    }

    pub(crate) fn settle(&mut self, tick: u64, near: u64) {
        self.confirm(tick);
        self.effects.settle(tick, near);
    }

    fn reset(&mut self) {
        self.controls.clear();
        self.effects.forget();
    }
}

#[derive(Default)]
pub(crate) struct ScreenEmissions {
    pub(crate) ledger: FeedbackLedger,
    /// What this machine ran ahead, until its picture reaches it.
    ahead: VecDeque<(u64, EventBuffers)>,
    queue: VecDeque<(u64, EventBuffers)>,
    serial: u64,
    /// The screen of a guest, which hears of some events before the match has borne them out.
    pub(crate) early: bool,
    /// The ticks played again so far, which are told once the world is back where it was.
    pub(crate) again: Vec<Happened>,
    /// How far the picture has come in a world played ahead.
    reached: u64,
    /// What the match has borne out, for the functions that wait for its word.
    certain: VecDeque<(u64, EventBuffers)>,
    certain_serial: u64,
}

impl ScreenEmissions {
    pub(super) fn predict(&mut self, batches: &VecDeque<Arc<Batch>>, confirmed: u64) {
        for batch in batches.iter().filter(|batch| batch.tick > confirmed) {
            for moment in moments(batch.tick) {
                let next = batch.events.select(|kind, index| {
                    moment_of(batch.tick, &batch.answers, kind, index) == moment
                        && control(&batch.ranges, batch.tick, kind, index)
                            .is_some_and(|key| self.ledger.first(key, moment))
                });
                self.deliver(moment, next);
            }
        }
    }

    /// Let the frame functions hear of these in the first picture that reaches this moment.
    pub(crate) fn deliver(&mut self, moment: u64, news: EventBuffers) {
        if news.lengths().any(|(_, count)| count != 0) {
            self.ahead.push_back((moment, news));
        }
    }

    /// The world is played ahead from the end of this tick on.
    pub(crate) const fn play_ahead(&mut self, tick: u64) {
        self.early = true;
        self.reached = at_the_end(tick);
    }

    /// Every tick after this one is about to be played again, and what no picture has reached of them is told anew.
    pub(crate) fn play_again(&mut self, after: u64) {
        self.ledger.play_again(after, self.reached);
        self.ahead
            .retain(|(moment, _)| *moment <= at_the_end(after));
    }

    /// The match has borne out all of these.
    pub(crate) fn certain(&mut self, events: &EventBuffers, skip: impl Fn(TypeId) -> usize) {
        if events.lengths().any(|(kind, count)| count > skip(kind)) {
            self.certain_serial += 1;
            let events = events.select(|kind, index| index >= skip(kind));
            self.certain.push_back((self.certain_serial, events));
            if self.certain.len() > UNDRAWN {
                self.certain.pop_front();
            }
        }
    }

    /// Whether the match bore something out that a function may not have read yet.
    pub(crate) fn has_certain(&self) -> bool {
        self.early && !self.certain.is_empty()
    }

    /// The picture shows what this machine ran ahead this far. What happened by then is there to read, and
    /// this answers whether that is anything new.
    pub(crate) fn reach(&mut self, moment: u64) -> bool {
        let before = self.serial;
        self.reached = self.reached.max(moment);
        let mut index = 0;
        while let Some((at, _)) = self.ahead.get(index) {
            if *at > moment {
                index += 1;
                continue;
            }
            let (_, events) = self.ahead.remove(index).expect("an event in the list");
            self.serial += 1;
            self.queue.push_back((self.serial, events));
            if self.queue.len() > UNDRAWN {
                self.queue.pop_front();
            }
        }
        if self.serial != before {
            self.ledger.reached(moment);
        }
        self.serial != before
    }

    pub(crate) fn append_certain<E: crate::Event>(&self, after: &mut u64, output: &mut Vec<E>) {
        for (_, events) in self.certain.iter().filter(|(serial, _)| *serial > *after) {
            output.extend_from_slice(events.read::<E>());
        }
        *after = self.certain_serial;
    }

    /// Whether this machine has not run an event of a tick ahead, so that the match is first to tell
    /// of it.
    pub(crate) fn is_news(&self, tick: u64, ranges: &[Range], kind: TypeId, index: usize) -> bool {
        control(ranges, tick, kind, index)
            .is_none_or(|key| !self.ledger.controls.contains_key(&key))
    }

    /// The match has told of this tick, so nothing before it is run ahead again.
    pub(crate) fn confirm(&mut self, tick: u64) {
        self.ledger.confirm(tick);
    }

    pub(crate) fn append<E: crate::Event>(&self, after: &mut u64, output: &mut Vec<E>) {
        for (_, events) in self.queue.iter().filter(|(serial, _)| *serial > *after) {
            output.extend_from_slice(events.read::<E>());
        }
        *after = self.serial;
    }

    pub(crate) fn reset(&mut self) {
        self.ledger.reset();
        self.ahead.clear();
        self.queue.clear();
        self.again.clear();
        self.certain.clear();
        // Keep the presentation cursor monotone across baseline repair.
    }
}

#[cfg(test)]
mod tests {
    use super::{Emission, FeedbackLedger, Player, TypeId};

    #[test]
    fn only_heard_feedback_survives_a_branch_change_until_confirmation() {
        let first = Emission {
            tick: 12,
            player: Player::FIRST,
            invocation: 3,
            kind: TypeId::of::<u32>(),
            ordinal: 0,
        };
        let second = Emission {
            ordinal: 1,
            ..first
        };
        let mut ledger = FeedbackLedger::default();
        assert!(ledger.first(first, 24));
        assert!(ledger.first(second, 25));
        ledger.reached(24);
        ledger.play_again(11, 24);
        assert!(!ledger.first(first, 24));
        assert!(ledger.first(second, 25));
        ledger.settle(12, 2);
        assert!(ledger.controls.is_empty());
        assert!(ledger.first(first, 24));
        ledger.reset();
        assert!(ledger.first(first, 24));
    }
}
