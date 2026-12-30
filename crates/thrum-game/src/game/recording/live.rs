//! The retained recording holds inputs, outcomes, and bounded image history.
//! A mark used to rewind a picture stays with its presentation.
use super::{RecordedRun, Recording};
use crate::game::session::handoff::{ReloadHandoff, ReloadImage, Restart};
use std::collections::VecDeque;
pub(in crate::game) const MAX_PENDING: usize = 4096;

#[derive(Default)]
pub(in crate::game) struct Live {
    pub(in crate::game) history: History,
    pub(in crate::game) transfer: Option<(u64, String)>,
}

/// What is remembered in all: at 60 ticks a second, five minutes.
const MOST_TICKS: usize = 18_000;
const MOST_IMAGE_BYTES: usize = 128 * 1024 * 1024;
/// The world a stretch begins with, beside what its recording says of it.
#[derive(Clone, Default)]
pub(in crate::game) struct Root {
    /// The world, for a recording that begins at the entry of a scene and so holds none.
    pub(in crate::game) image: Option<ReloadImage>,
    pub(in crate::game) restart: Option<Restart>,
    /// The clock of the screen.
    pub(in crate::game) seconds: f64,
}

pub(in crate::game) struct Stretch {
    pub(in crate::game) run: Recording,
    pub(in crate::game) root: Root,
}

/// A stretch as it is read, whether it is over or under way.
#[derive(Clone, Copy)]
pub(in crate::game) struct Played<'a> {
    pub(in crate::game) run: &'a RecordedRun,
    pub(in crate::game) root: &'a Root,
}

impl Played<'_> {
    pub(in crate::game) fn last(self) -> u64 {
        last(self.run)
    }

    /// The world this stretch begins with, for a game that is to go on from it.
    pub(in crate::game) fn handoff(self) -> Option<ReloadHandoff> {
        let image = self.run.image.as_ref().or(self.root.image.as_ref())?;
        let restart = self.root.restart.clone();
        Some(ReloadHandoff::at(image.clone(), restart, self.root.seconds))
    }
}

pub(in crate::game) fn last(run: &RecordedRun) -> u64 {
    let entry = run.ticks.last();
    entry.map_or(run.initial_tick(), |entry| entry.tick)
}

/// What is remembered before the recording under way, and after it.
#[derive(Default)]
pub(in crate::game) struct History {
    pub(in crate::game) earlier: VecDeque<Stretch>,
    /// Where the recording under way begins.
    pub(in crate::game) root: Root,
    /// Everything from the tick that this game was sent back to, until it is played differently.
    pub(in crate::game) ahead: Vec<Stretch>,
    /// The ticks after which the next image is taken.
    pub(in crate::game) length: usize,
    /// What the screen noted in the stretch under way.
    pub(in crate::game) observations: usize,
}

impl History {
    pub(in crate::game) fn trim(&mut self) {
        let over = |history: &Self| {
            let ticks: usize = history
                .earlier
                .iter()
                .map(|part| part.run.0.ticks.len())
                .sum();
            let images = history
                .earlier
                .iter()
                .filter_map(|part| part.run.0.image.as_ref());
            let bytes: usize = images.map(|image| image.bytes.len()).sum();
            ticks > MOST_TICKS || bytes > MOST_IMAGE_BYTES
        };
        while self.earlier.len() > 1 && over(self) {
            self.earlier.pop_front();
        }
    }
}
