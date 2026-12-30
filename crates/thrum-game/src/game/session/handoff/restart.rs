//! A portable scene entry and the identity counters that belong to it.
use crate::data::value::{LIMIT, encode};
use serde::{Deserialize, Serialize};

use crate::{
    execution::program::Program,
    runtime::{AuthorityState, EntryCounts, ValueRef},
};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Restart {
    scene: String,
    schema: String,
    bytes: Vec<u8>,
    pub(in crate::game) counts: EntryCounts,
    /// The counts at which the running scene was entered, where `counts` are those it has reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entered: Option<EntryCounts>,
}

impl Restart {
    pub(in crate::game) fn read(record: &str) -> Option<Self> {
        (record.len() <= LIMIT * 5)
            .then(|| serde_json::from_str(record).ok())
            .flatten()
    }

    pub(in crate::game) fn at_current(state: &AuthorityState) -> Option<Self> {
        let mut restart = Self::at_start(state, EntryCounts::at_entry(state))?;
        restart.entered = state.entry_counts;
        Some(restart)
    }
    /// The same entry with the identities that the scene gave out when it was entered, for a game
    /// of its own. In the running game they are taken.
    #[cfg(feature = "dev")]
    pub(in crate::game) fn with_first_counts(mut self) -> Self {
        self.counts = self.entered.unwrap_or(self.counts);
        self
    }

    pub(in crate::game) fn at_start(state: &AuthorityState, counts: EntryCounts) -> Option<Self> {
        let value = state.stage.scene_value.as_ref()?;
        let bytes = encode(value.0.as_ref())?;
        Some(Self {
            scene: crate::names::presented(value.0.label()).into_owned(),
            schema: format!("{:032x}", value.0.saved()),
            bytes,
            counts,
            entered: None,
        })
    }

    pub(in crate::game) fn resolve(&self, program: &Program) -> Result<ValueRef, String> {
        let (_, names) = program
            .names()
            .0
            .iter()
            .enumerate()
            .find(|(index, _)| crate::names::presented(program.scene_label(*index)) == self.scene)
            .ok_or("its name is gone")?;
        let [saved, with_paths] = names.saved;
        if ![saved, with_paths, names.schema, names.former_schema]
            .into_iter()
            .any(|schema| self.schema == format!("{schema:032x}"))
        {
            return Err("its fields changed".into());
        }
        (names.portable)(&self.bytes, program.content.as_ref())
    }

    pub(in crate::game) fn warning(&self, issue: &str, fallback: &str) -> String {
        format!(
            "T0311: could not return to {}: {issue}; started in {} instead",
            self.scene,
            short_name(fallback)
        )
    }
}

fn short_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}
