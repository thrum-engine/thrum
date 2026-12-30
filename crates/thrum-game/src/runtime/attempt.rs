//! What a rule can borrow and record against the current attempt.
//! Parameter binding has no need for the committed world or its schedule.
pub(crate) use super::candidate::Candidate;
use crate::{Event, run::requests::Requests};
use std::{
    any::TypeId,
    sync::{Arc, Mutex},
};

impl Candidate {
    /// A read-only query can refuse a tick without borrowing other requests.
    /// The loan shares the candidate's existing allocation.
    pub(crate) fn refusals(&self) -> Arc<dyn crate::space::requests::Refuse> {
        Arc::<Mutex<Requests>>::clone(&self.requests)
    }

    /// Lend only the row stores that can record cuts and bends. A
    /// transform can also need a cut for a picture with no spatial rules.
    pub(crate) const fn path_writer(&self) -> crate::space::path::Writer<'_> {
        let tracking = self.state.environment.space_cell.is_some()
            || self.state.environment.space3d
            || self.state.presentation;
        crate::space::path::Writer::new(
            tracking,
            &self.derived.space,
            #[cfg(not(thrum_flat))]
            &self.derived.space3d,
        )
    }

    /// A rule reads what a player did in this tick: what it sends is an answer that a hand waits for.
    pub(crate) fn hear_a_hand(&self) {
        self.answers
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the calls since the last question read what a player did.
    pub(crate) fn heard_a_hand(&mut self) -> bool {
        std::mem::take(self.answers.get_mut())
    }

    /// Keep what a rule sent, and that it answers a hand if it does.
    pub(crate) fn send_events<E: Event>(&mut self, events: &mut Vec<E>) {
        if *self.answers.get_mut() && !events.is_empty() {
            let from = self.events.read::<E>().len();
            let answer = (TypeId::of::<E>(), from..from + events.len());
            self.answered.push(answer);
        }
        self.events.extend(events.drain(..));
    }
}
