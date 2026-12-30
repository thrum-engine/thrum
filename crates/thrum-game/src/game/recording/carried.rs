//! A recorded turn played as a turn of this game: the world it started from, brought over as a
//! saved rule brings one over, and its inputs by the name of each action.
//!
//! This is no replay. A replay reproduces a world, and refuses rules that would make another. Here
//! the other world is the point: it shows what a changed rule makes of the same hands.

use serde_json::{Value, json};

use super::{Committed, DevEdit, Input};
use crate::input::frame::{
    Maps,
    carry::{Before, Carry, Part},
};

/// The most sentences kept about what these rules cannot take over.
const MOST_LEFT: usize = 16;

pub(in crate::game) struct Carried {
    entries: Vec<Committed>,
    /// The tick this game began the turn at, and the one the recording did.
    started: u64,
    recorded: u64,
    same_rules: bool,
    /// Why the turn's world was not kept, when its scene was entered again instead.
    world: Option<String>,
    carry: Carry,
    root: Option<Part>,
    /// The next tick to play, and every seat's last sample before it.
    before: (usize, Before),
    /// Whether the run says which actions its frames hold.
    names_actions: bool,
    left: Vec<String>,
    settings: Vec<Setting>,
    /// The first tick whose world is not the recorded one.
    parted: Option<u64>,
    /// Whether the world waits for a tool between ticks.
    held: bool,
    /// The tool owns an intent while the turn waits. A cloned component would
    /// overwrite unrelated changes made before the admitting tick.
    pub(super) waiting_edit: Option<DevEdit>,
}

/// A setting that stands elsewhere in the turn's first world than these rules start it.
pub(in crate::game) struct Setting {
    pub(in crate::game) key: String,
    pub(in crate::game) turn: Value,
    pub(in crate::game) rules: Value,
    /// The rules' start was edited since, and the turn had it where they put it. So it starts where
    /// they put it now, or the edit would not show.
    pub(in crate::game) anew: bool,
}

/// A turn selected by the host. A fresh cursor always starts at the same
/// root as its inputs and has no speculative tool edits.
pub(in crate::game) struct Turn {
    pub(in crate::game) entries: Vec<Committed>,
    pub(in crate::game) started: u64,
    pub(in crate::game) recorded: u64,
    pub(in crate::game) same_rules: bool,
    pub(in crate::game) world: Option<String>,
    pub(in crate::game) carry: Carry,
    pub(in crate::game) root: Option<Part>,
    pub(in crate::game) names_actions: bool,
    pub(in crate::game) settings: Vec<Setting>,
}

impl Carried {
    pub(in crate::game) fn new(turn: Turn) -> Self {
        let Turn {
            entries,
            started,
            recorded,
            same_rules,
            world,
            carry,
            root,
            names_actions,
            settings,
        } = turn;
        Self {
            entries,
            started,
            recorded,
            same_rules,
            world,
            carry,
            before: (0, Before::root(root.as_ref())),
            root,
            names_actions,
            settings,
            left: Vec::new(),
            parted: None,
            held: true,
            waiting_edit: None,
        }
    }

    pub(in crate::game) const fn same_rules(&self) -> bool {
        self.same_rules
    }
    pub(in crate::game) const fn held(&self) -> bool {
        self.held
    }
    pub(in crate::game) const fn hold(&mut self, held: bool) {
        self.held = held;
    }
    pub(in crate::game) fn remaining(&self, at: usize) -> Vec<Committed> {
        self.entries[at..].to_vec()
    }
    pub(in crate::game) fn leave_at(&mut self, at: usize) {
        self.entries.truncate(at);
    }
    pub(in crate::game) fn settings(&self) -> &[Setting] {
        &self.settings
    }
    pub(in crate::game) fn next_edit(&mut self) -> Option<DevEdit> {
        self.waiting_edit.take()
    }
    pub(in crate::game) const fn started(&self) -> bool {
        self.before.0 > 0
    }

    /// Keep observations and outcomes in history. Only the input belongs
    /// to the next tick, and a rewind rebuilds the frame prefix in order.
    pub(in crate::game) fn sample(
        &mut self,
        at: usize,
        tick: u64,
        maps: &Maps,
    ) -> crate::Result<(Input, Option<DevEdit>)> {
        let mut input = self.entries[at].input.clone();
        if self.before.0 != at {
            // The world was rewound, so the samples before this tick are read again.
            let mut before = Before::root(self.root.as_ref());
            for earlier in &self.entries[..at] {
                before.pass(&earlier.input.frames);
            }
            self.before = (at, before);
        }
        let (next, before) = &mut self.before;
        let gone = before.carry(&self.carry, &mut input.frames, maps)?;
        *next += 1;
        let gone = gone.iter();
        self.leave(
            tick,
            gone.map(|name| format!("these rules have no action {name}")),
        );

        let edit = input.edit.clone();
        Ok((input, edit))
    }
    pub(in crate::game) fn observe(&mut self, at: usize, tick: u64, digest: u64) -> Option<bool> {
        if self.entries[at].digest != digest {
            self.parted.get_or_insert(tick);
        } else if self.parted.is_some_and(|parted| parted >= tick) {
            self.parted = None;
        }
        self.entries[at].tool_hold
    }

    pub(in crate::game) fn at(&self, tick: u64) -> Option<usize> {
        let at = usize::try_from(tick.checked_sub(self.started)?).ok()?;
        (at < self.entries.len()).then_some(at)
    }

    /// Reserve the encoded commands before offering the remaining slots to a tool.
    pub(in crate::game) fn command_count(&self, tick: u64) -> usize {
        self.at(tick)
            .map_or(0, |at| self.entries[at].input.commands.len())
    }

    /// The tick that the turn's last input makes.
    pub(in crate::game) const fn end(&self) -> u64 {
        self.started + self.entries.len() as u64
    }

    /// Whether what was done since makes another world than the recorded one.
    pub(in crate::game) const fn strayed(&self) -> bool {
        self.parted.is_some()
    }

    pub(in crate::game) fn leave(&mut self, tick: u64, why: impl IntoIterator<Item = String>) {
        for why in why {
            // A cause that comes back each tick is said once, with the first tick it came at.
            let known = self.left.iter().any(|left| left.starts_with(&why));
            if !known && self.left.len() < MOST_LEFT {
                self.left.push(format!("{why}, from tick {tick}"));
            }
        }
    }

    pub(in crate::game) fn status(&self, tick: u64) -> Value {
        json!({
            "same_rules": self.same_rules,
            "world": self.world.as_ref().map_or_else(|| "kept".to_owned(), |why| format!("entered again: {why}")),
            "started": self.started,
            "recorded_from": self.recorded,
            "ticks": self.entries.len(),
            "played": tick.saturating_sub(self.started).min(self.entries.len() as u64),
            "left_out": self.left,
            "settings": self.settings.iter().map(|setting| {
                let starts = if setting.anew { &setting.rules } else { &setting.turn };
                let row = json!({"recorded": setting.turn, "rules": setting.rules, "starts": starts});
                (setting.key.clone(), row)
            }).collect::<serde_json::Map<_, _>>(),
            "names_actions": self.names_actions,
            "parted_from_recording": self.parted,
        })
    }
}

#[cfg(test)]
mod tests;
