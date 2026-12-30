//! The replay cursor, admitted tick and expected digest stay with the recording.
use super::{Playback, TickInputs};
use crate::{
    Error,
    game::observation::{Observation, ScreenEvent as Raw},
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

impl Playback {
    pub(in crate::game) fn unmatched_rules(&self) -> Option<&str> {
        (!self.compare).then_some(self.rules.as_str())
    }

    pub(in crate::game) fn only_root(&self, tick: u64) -> bool {
        self.first == self.last && tick == self.first
    }

    pub(in crate::game) fn trace_bounds(&self, current: u64) -> (u64, u64) {
        (self.first.max(current), self.last)
    }
}

pub(in crate::game) fn changes(before: &Value, after: &Value) -> Vec<Value> {
    let keys = |v: &Value| {
        v.as_object()
            .into_iter()
            .flat_map(|m| m.keys().cloned())
            .collect::<BTreeSet<_>>()
    };
    keys(before)
        .union(&keys(after))
        .filter(|&key| before[key] != after[key])
        .map(|key| json!({"path":key,"before":before[key],"after":after[key]}))
        .collect()
}

pub(in crate::game) fn invalid_tick(tick: u64) -> Error {
    Error::refused(
        "T0901",
        format!("tick {tick}"),
        "outside the committed recording",
        "Select a committed tick after the recording root.",
    )
}

pub(in crate::game) fn incompatible() -> Error {
    Error::refused(
        "T0902",
        "recording",
        "incompatible rules digest",
        "Trace with the matching game build.",
    )
}

/// A trace pauses here for an optional submission of T - 1. The input and
/// original digest belong to the same entry in the ordinary D1 replay.
pub(in crate::game) struct Ready {
    pub(in crate::game) input: TickInputs,
    pub(in crate::game) expected: u64,
    pub(in crate::game) tool_hold: Option<bool>,
    pub(in crate::game) events: Vec<Observation>,
    pub(in crate::game) split: usize,
    pub(in crate::game) probe: Option<Vec<Raw>>,
    pub(in crate::game) before: Value,
    /// What follows the tick, for a session that goes on to a later one.
    pub(in crate::game) rest: Playback,
}

/// A replay stopped after a tick it has committed.
pub(in crate::game) struct Stopped {
    /// The inputs of that tick and what follows it. A tick with an input of its own put in, and a
    /// recording with no commit, have nothing after them.
    pub(in crate::game) rest: Option<(TickInputs, Playback)>,
}

pub(in crate::game) enum Session {
    #[cfg(any(test, not(target_os = "ios")))]
    Waiting(Box<(Option<Playback>, crate::game::assets::Assets)>),
    Before(Box<Ready>),
    /// The replay stands still after a tick. `None` when it could not get there.
    Frozen(Option<Box<Stopped>>),
}
