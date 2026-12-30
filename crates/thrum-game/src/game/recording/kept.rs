//! What a development session keeps outside its program, so that a rule which never comes back or a
//! crash ends the program and not the session.
//!
//! In the folder that the tool names is the run since the last launch or reload, a pair of lines for each tick
//! that worked. When the tool has to start the program again it leaves why beside it, and the game goes
//! on from the last of those ticks.

use std::path::Path;

use serde_json::Value;

use super::{Recording, STREAM, Stream};
use crate::{Error, Result};

const RUN: &str = "run.thrum-rec";
/// Why the program before this one ended.
const WHY: &str = "stopped.json";

/// The file of the run, and how much of the running recording it holds.
struct Kept {
    file: Stream,
    root: (u64, u64),
    ticks: usize,
}

pub(super) struct Recovery {
    folder: std::path::PathBuf,
    kept: Option<Kept>,
}

impl Recovery {
    pub(super) fn new(folder: std::path::PathBuf) -> Self {
        Self { folder, kept: None }
    }
    pub(super) fn reset(&mut self) {
        self.kept = None;
    }

    /// Keep a still-running tick separately from completed ticks. An
    /// automatic relaunch can resume the safe prefix without looping on a
    /// hanging rule. Explicit playback still has the input that caused it.
    pub(super) fn admit(
        &mut self,
        tick: u64,
        input: Option<&super::Input>,
        Recording(run): &Recording,
    ) {
        let folder = &self.folder;
        let root = (run.initial_tick(), run.initial_digest);
        if self
            .kept
            .as_ref()
            .is_none_or(|kept| kept.root != root || kept.ticks != run.ticks.len())
        {
            self.kept = Kept::write(folder, run, root).ok();
        }
        let Some(kept) = &mut self.kept else { return };
        let sent = match input {
            Some(input) => kept.file.begin(tick, input),
            None => kept.file.refuse(tick),
        };
        if sent.is_err() {
            self.kept = None;
        }
    }

    /// Bring the file up to the last tick. One that cannot be written leaves the game as it is: the
    /// session then starts anew when its program ends.
    pub(super) fn commit(&mut self, Recording(run): &Recording) {
        let folder = &self.folder;
        let root = (run.initial_tick(), run.initial_digest);
        let follows = |kept: &&mut Kept| kept.root == root && kept.ticks + 1 == run.ticks.len();
        if let Some(kept) = self.kept.as_mut().filter(follows) {
            let last = run.ticks.last().expect("a tick follows");
            if kept.file.finish(last).is_ok() {
                kept.ticks += 1;
                return;
            }
        }
        self.kept = Kept::write(folder, run, root).ok();
    }
}

impl Kept {
    /// Write the whole run, and only then put it in the place of the one before.
    fn write(folder: &Path, run: &super::RecordedRun, root: (u64, u64)) -> Result<Self> {
        use std::io::Write as _;
        let error = |why: std::io::Error| Error::invalid("the session's run", why.to_string());
        let next = folder.join("next.thrum-rec");
        let mut file = std::fs::File::create(&next).map_err(error)?;
        file.write_all(STREAM).map_err(error)?;
        let mut file = Stream {
            file,
            bytes: STREAM.len() as u64,
            admitted: None,
        };
        file.append(&run.without_ticks())?;
        for tick in &run.ticks {
            file.begin(tick.tick, &tick.input)?;
            file.finish(tick)?;
        }
        std::fs::rename(&next, folder.join(RUN)).map_err(error)?;
        Ok(Self {
            file,
            root,
            ticks: run.ticks.len(),
        })
    }
}

pub(in crate::game) struct Resume {
    pub(in crate::game) run: Recording,
    pub(in crate::game) why: Value,
    pub(in crate::game) held: Option<bool>,
}
pub(in crate::game) fn reopen(recovery: Option<&Path>) -> Result<Option<Resume>> {
    let Some(folder) = recovery else {
        return Ok(None);
    };
    let Ok(why) = std::fs::read(folder.join(WHY)) else {
        return Ok(None);
    };
    // Whatever comes of it, a start after this one is an ordinary one.
    let _taken = std::fs::remove_file(folder.join(WHY));
    let why: Value =
        serde_json::from_slice(&why).map_err(|why| Error::invalid(WHY, why.to_string()))?;
    let mut run = Recording::read(folder.join(RUN))?;
    run.0.pending = None;
    let last = run.0.ticks.last();
    let held = last.map_or(run.0.tool_hold, |tick| tick.tool_hold);

    Ok(Some(Resume { run, why, held }))
}
