//! One controller's prediction history. Its samples never keep the match alive.
use super::emissions::{self, ScreenEmissions};
use crate::{
    Entity, Player,
    definition::column::controller::Columns,
    runtime::{AuthorityState, EmissionRange, Resources},
};
use std::{collections::VecDeque, sync::Arc};

/// One local character and the read state of its registered control lines.
/// It cannot reach the authoritative world, its slots, or its other rows.
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub(crate) tick: u64,
    pub(crate) entity: Entity,
    pub(crate) player: Player,
    pub(crate) state: AuthorityState,
    pub(crate) columns: Columns,
    pub(crate) resources: Arc<Resources>,
    pub(super) failed: bool,
    pub(crate) emissions: EventHistory,
}

#[derive(Clone, Default)]
pub(crate) struct EventHistory(VecDeque<Arc<emissions::Batch>>);

impl EventHistory {
    pub(in crate::game) fn display(&self, screen: &mut ScreenEmissions, confirmed: u64) {
        screen.predict(&self.0, confirmed);
    }

    pub(crate) fn record(
        &mut self,
        tick: u64,
        span: u64,
        events: crate::runtime::EventBuffers,
        ranges: Vec<EmissionRange>,
        answers: Vec<crate::runtime::Answer>,
    ) {
        self.0
            .retain(|batch| batch.tick.saturating_add(span) > tick);
        if !ranges.is_empty() {
            self.0.push_back(Arc::new(emissions::Batch {
                tick,
                events,
                ranges,
                answers,
            }));
        }
    }
}
