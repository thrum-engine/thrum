//! What a rule's parameter looked at one by one, told to the world when the rule ends.

use std::sync::atomic::{AtomicU64, Ordering};

use thrum_core::sim::WorldTxn;

/// A count for the tests that hold a query to what it finds and not to what there is. Only a
/// build with debug assertions counts, so that the threads of a finished game's `par_each` never
/// wait for each other's queries.
#[derive(Default)]
pub(crate) struct Looked(AtomicU64);

impl Looked {
    pub(crate) fn at(&self, things: usize) {
        if cfg!(debug_assertions) {
            self.0.fetch_add(things as u64, Ordering::Relaxed);
        }
    }

    pub(crate) fn tell(&mut self, world: Option<&WorldTxn<'_>>) {
        let things = std::mem::take(self.0.get_mut());
        if let Some(world) = world {
            world.look_at(usize::try_from(things).unwrap_or(usize::MAX));
        }
    }
}
