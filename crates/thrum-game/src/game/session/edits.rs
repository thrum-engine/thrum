//! A match edit waits for one wire slot, then for a local confirmation.
//! Turn it into an action once, before promising a reply. The match still
//! evaluates the edit against the committed world at admission.
use std::collections::VecDeque;

use crate::{Error, Result, game::recording::DevEdit, input::frame::session::Sample};

#[derive(Default)]
pub(in crate::game) struct MatchEdits {
    waiting: VecDeque<(Sample, u64)>,
    sent: VecDeque<u64>,
}

impl MatchEdits {
    pub(in crate::game) fn queue(&mut self, edit: &DevEdit, id: u64) -> Result {
        let sample = Sample::dev_edit(edit).ok_or_else(|| {
            Error::invalid("dev edit", "the dev edit exceeds the match action limit")
        })?;
        self.waiting.push_back((sample, id));
        Ok(())
    }

    /// Keep the existing limit of one edit per tick, even in a larger batch.
    pub(in crate::game) fn stage(&mut self, orders: &mut Vec<Sample>, limit: usize) {
        if orders.len() < limit
            && let Some((sample, id)) = self.waiting.pop_front()
        {
            orders.push(sample);
            self.sent.push_back(id);
        }
    }

    pub(in crate::game) fn answer(&mut self) -> Option<u64> {
        self.sent.pop_front()
    }

    pub(super) fn abandon(&mut self) -> impl Iterator<Item = u64> {
        self.waiting
            .drain(..)
            .map(|(_, id)| id)
            .chain(self.sent.drain(..))
    }
}
