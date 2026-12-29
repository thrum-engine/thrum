//! Revisions are scoped to one live connection. They also change when the game
//! changes its own control, or an older world is loaded between two edits.

use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Edits {
    pub(crate) revisions: thrum_link::EditRevisions,
    waiting: BTreeMap<u64, (String, Option<Value>)>,
}

impl Edits {
    pub(crate) fn pending(&self, key: &str) -> bool {
        self.waiting.values().any(|(held, _)| held == key)
    }

    pub(crate) fn wait(&mut self, request: u64, key: String, admitted: Option<Value>) {
        self.waiting.insert(request, (key, admitted));
    }

    pub(crate) fn take(&mut self, request: u64) -> Option<(String, Option<Value>)> {
        self.waiting.remove(&request)
    }

    pub(crate) fn carried(&self) -> impl Iterator<Item = u64> + '_ {
        self.waiting
            .iter()
            .filter_map(|(&id, (_, admitted))| admitted.is_none().then_some(id))
    }
}
