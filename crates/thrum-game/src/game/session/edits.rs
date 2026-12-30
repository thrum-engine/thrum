//! A match edit waits for one wire slot, then for a local confirmation.
//! Turn it into an action once, before promising a reply. The match still
//! evaluates the edit against the committed world at admission.
use std::collections::VecDeque;

use crate::{Error, Result, game::recording::DevEdit, input::frame::session::Sample};

#[derive(Default)]
pub(super) struct MatchEdits {
    waiting: VecDeque<(Sample, u64)>,
    sent: VecDeque<u64>,
}

impl super::MatchState {
    pub(in crate::game) fn queue_edit(&mut self, edit: &DevEdit, id: u64) -> Result {
        let sample = Sample::dev_edit(edit).ok_or_else(|| {
            Error::invalid("dev edit", "the dev edit exceeds the match action limit")
        })?;
        self.edits.waiting.push_back((sample, id));
        Ok(())
    }

    /// Keep the existing limit of one edit per tick, even in a larger batch.
    pub(in crate::game) fn stage_edit(&mut self, orders: &mut Vec<Sample>, limit: usize) {
        if orders.len() < limit
            && let Some((sample, id)) = self.edits.waiting.pop_front()
        {
            orders.push(sample);
            self.edits.sent.push_back(id);
        }
    }

    pub(in crate::game) fn answer_edit(&mut self) -> Option<u64> {
        self.edits.sent.pop_front()
    }

    pub(in crate::game) fn abandon_edits(&mut self) -> impl Iterator<Item = u64> {
        self.edits
            .waiting
            .drain(..)
            .map(|(_, id)| id)
            .chain(self.edits.sent.drain(..))
    }
}
