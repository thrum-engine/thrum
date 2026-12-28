use std::sync::{Arc, Mutex};
use thrum_core::noted::Notes;

/// Only pipeline construction touches the observer. No submitted draw takes its lock.
#[derive(Clone, Debug, Default)]
pub(super) struct Observer(Arc<Mutex<Notes>>);

impl Observer {
    pub(super) fn follow(&self, run: &Notes) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone_from(run);
    }

    pub(super) fn current(&self) -> Notes {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}
