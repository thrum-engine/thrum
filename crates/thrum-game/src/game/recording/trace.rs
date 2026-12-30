//! The replay cursor, admitted tick and expected digest stay with the recording.
use super::{Playback, Recording, ReplaySource, TestGame, TickInputs, verify};
use crate::{
    Error, Result,
    game::{
        assets::Assets,
        observation::{Observation, ScreenEvent as Raw},
    },
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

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

/// A tick the recording does not hold. Its first tick is the root the replay starts from, so the
/// ticks a trace can commit run from the one after it to its last.
fn outside_recording(tick: u64, first: u64, last: u64) -> Error {
    let range = if last > first {
        format!("; a trace can commit ticks {} to {last}", first + 1)
    } else {
        String::new()
    };
    Error::refused(
        "T0901",
        format!("tick {tick}"),
        format!(
            "outside the committed recording, whose first tick is {first} and last is {last}{range}"
        ),
        "Choose a tick after the recording's first tick and no later than its last.",
    )
}

/// A recording made under other rules: a replay reproduces digests only under the rules that
/// made it.
pub(super) fn other_rules(recorded: &str, current: &str) -> Error {
    Error::refused(
        "T0902",
        "recording",
        format!(
            "it was recorded under the rule set {recorded}, and this game's rule set is {current}"
        ),
        "Record the run again under these rules, or replay its inputs under the new rules with \
         play_recording in a test.",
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
    Waiting(Box<(Option<Playback>, Assets)>),
    Before(Box<Ready>),
    /// The replay stands still after a tick. `None` when it could not get there.
    Frozen(Option<Box<Stopped>>),
}

pub(in crate::game) trait OpenTrace: Sized {
    fn open_trace(self, run: Recording, tick: u64) -> Result<TestGame>;
}

impl<T: ReplaySource> OpenTrace for T {
    fn open_trace(self, run: Recording, tick: u64) -> Result<TestGame> {
        let current = self.replay_digest().unwrap_or("unchecked");
        if current != run.0.rules {
            return Err(other_rules(&run.0.rules, current));
        }
        if !run.0.ticks.iter().any(|entry| entry.tick == tick) {
            let last = run
                .0
                .ticks
                .last()
                .map_or(run.0.initial_tick(), |entry| entry.tick);
            return Err(outside_recording(tick, run.0.initial_tick(), last));
        }
        self.open_playback(run)
    }
}

/// A decoded tick, with the original screen events in playback order.
pub(in crate::game) struct Decoded {
    pub(in crate::game) tick: u64,
    pub(in crate::game) digest: u64,
    pub(in crate::game) input: TickInputs,
    pub(in crate::game) tool_hold: Option<bool>,
    pub(in crate::game) screen_events: Vec<Observation>,
}

impl Playback {
    pub(in crate::game) fn check_revision(&self, game: &TestGame) -> Result {
        if !self.compare {
            return Err(other_rules(
                &self.rules,
                game.definition.rules_digest().unwrap_or("unchecked"),
            ));
        }
        Ok(())
    }

    pub(in crate::game) fn only_root(&self, tick: u64) -> bool {
        self.first == self.last && tick == self.first
    }

    pub(in crate::game) fn check_tick(&self, game: &TestGame, tick: u64) -> Result {
        self.check_revision(game)?;
        let first = self.first.max(game.committed_tick());
        if !(first < tick && tick <= self.last) {
            return Err(outside_recording(tick, first, self.last));
        }
        Ok(())
    }

    pub(in crate::game) fn trace_next(
        &mut self,
        game: &TestGame,
        progress: impl FnOnce(u64),
    ) -> Result<Option<Decoded>> {
        let Some(entry) = self.remaining.next() else {
            return Ok(None);
        };
        let current = game.committed_tick();
        progress(current);
        if current.checked_add(1) != Some(entry.tick) {
            return Err(invalid_tick(entry.tick));
        }
        Ok(Some(Decoded {
            tick: entry.tick,
            digest: entry.digest,
            input: entry.input.decode(game)?,
            tool_hold: entry.tool_hold,
            screen_events: entry.screen_events,
        }))
    }
}

pub(in crate::game) fn verify_recorded(game: &TestGame, tick: u64, expected: u64) -> Result {
    verify(game, true, tick, expected)
}
