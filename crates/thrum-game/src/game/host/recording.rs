//! Open a recording on a checked game, or append the admitted turn and its outcome.
//! The wire reader has no means to advance a session.
#[cfg(any(
    all(thrum_play, target_os = "macos"),
    all(feature = "dev", not(target_arch = "wasm32"))
))]
use crate::game::recording::{STREAM, Stream};
use crate::game::{
    recording::{
        Audience, Committed, FORMAT, Input, Playback, RecordedRun, RecordedStep, Recording,
        ReplayStep, Start, Terms, unchecked,
    },
    restart,
};
use crate::{Error, Game, Result, TestGame, run::input::TickInputs};
use std::path::Path;

/// A run begins either at the game's entry or in an already running world.
pub(super) enum Opening {
    Entry(Start),
    Image(crate::game::reload::ReloadImage),
}

impl Input {
    pub(in crate::game) fn decode(self, game: &TestGame) -> Result<TickInputs> {
        self.decode_on(game, Terms::EVERY_INPUT)
    }
    pub(in crate::game) fn decode_on(
        self,
        game: &TestGame,
        terms: Terms<'_>,
    ) -> Result<TickInputs> {
        self.resolve(
            game.definition.program(),
            &game.session.world().state().offers,
            #[cfg(feature = "dev")]
            |edit| game.prepare_recorded_edit(edit),
            terms,
        )
    }
}

impl TestGame {
    /// History already owns this tick. Reattach exactly what had been observed
    /// on the old branch, even if several rewinds interleaved with replays.
    pub(in crate::game) fn rejoin_recording(&mut self) {
        let tick = self.committed_tick();
        let record = self.session.record_mut();
        let Some(recording) = &mut record.recording else {
            return;
        };
        if let Some(entry) = record.displaced.recover(tick) {
            record.screen_events.clear();
            recording.0.ticks.push(entry);
            return;
        }
        // Recording began after the rewind. The retained input is authoritative.
        match Input::capture(&self.session.world().authority().inputs) {
            Ok(input) => self.record_commit(input),
            Err(error) => {
                self.session.record_mut().recording = None;
                self.session.warnings().push(error.to_string());
            }
        }
    }
}

impl TestGame {
    /// Record admitted inputs from this point of the game.
    ///
    /// A recording begun at the game's entry starts from its seed and first scene. One begun
    /// after the test changed the world, or after it stepped, starts from an image of the world
    /// as it is now, and its first tick is this one.
    ///
    /// ```
    /// fn start(game: &mut thrum::TestGame) -> thrum::Result { game.start_recording() }
    /// ```
    /// # Errors
    /// The rules are not checkable or the world cannot be written as an image.
    pub fn start_recording(&mut self) -> Result {
        let run = self.recording_here()?;
        self.session.record_mut().begin(run);
        Ok(())
    }

    fn recording_here(&self) -> Result<Recording> {
        let rules = self.definition.rules_digest().ok_or_else(unchecked)?;
        let digest = self.digest();
        let at_entry = self.session.record().initial_digest == Some(digest)
            && self.session.world().tick()
                == self
                    .session
                    .record()
                    .initial_image
                    .as_ref()
                    .map_or(0, |image: &crate::game::reload::ReloadImage| image.tick);
        let moved = Some(self.moved_settings()?);
        let record = self.session.record();
        if at_entry
            && record.initial_image.is_none()
            && let Some(start) = &record.initial_entry
        {
            return Ok(self.recording_from(Opening::Entry(start.clone()), rules, digest, moved));
        }
        let image = match &record.initial_image {
            Some(image) if at_entry => image.clone(),
            _ => self.world_image("recording")?,
        };
        Ok(self.recording_from(Opening::Image(image), rules, digest, moved))
    }

    /// The scene entry travels with every image, in case the next rules cannot read the world.
    pub(super) fn recording_from(
        &self,
        opening: Opening,
        rules: &str,
        digest: u64,
        moved: Option<Vec<String>>,
    ) -> Recording {
        let (start, image, restart) = match opening {
            Opening::Entry(start) => (Some(start), None, None),
            Opening::Image(image) => (None, Some(image), restart::Restart::record_struct(self)),
        };
        Recording(RecordedRun {
            format: FORMAT,
            rules: rules.into(),
            start,
            image,
            ended_at_reload: false,
            actions: self.definition.program().input.frame_layout(),
            restart,
            moved,
            initial_digest: digest,
            tool_hold: self.screens.active().tool_hold(),
            ticks: Vec::new(),
            pending: None,
            cut_off: false,
            sent: None,
        })
    }

    /// A change the test made between ticks is not an input, so a recording in progress starts
    /// again from the world as the change left it.
    pub(in crate::game) fn restart_recording_after_change(&mut self) -> Result {
        #[cfg(feature = "dev")]
        {
            self.session.record_mut().edits += 1;
        }
        #[cfg(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        ))]
        if self.session.record().recorded_file.is_some() {
            return Ok(());
        }
        let Some(recording) = &self.session.record().recording else {
            return Ok(());
        };
        let image = self.world_image("recording")?;
        let restarted = self.recording_from(
            Opening::Image(image),
            &recording.0.rules,
            self.digest(),
            Some(self.moved_settings()?),
        );
        self.session.record_mut().begin(restarted);
        Ok(())
    }

    /// Finish recording and return its committed history.
    ///
    /// ```
    /// fn finish(game: &mut thrum::TestGame) -> Option<thrum::Recording> {
    ///     game.finish_recording()
    /// }
    /// ```
    pub const fn finish_recording(&mut self) -> Option<Recording> {
        self.session.record_mut().recording.take()
    }

    /// End an active recording at a live code reload, marking it as ended at reload.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// assert!(game.__finish_recording_at_reload().is_none());
    /// ```
    #[doc(hidden)]
    pub fn __finish_recording_at_reload(&mut self) -> Option<Recording> {
        self.finish_recording_at_reload()
    }

    pub(crate) fn finish_recording_at_reload(&mut self) -> Option<Recording> {
        let mut recording = self.session.record_mut().recording.take()?;
        recording.0.ended_at_reload = true;
        Some(recording)
    }

    #[cfg(any(
        all(thrum_play, target_os = "macos"),
        all(feature = "dev", not(target_arch = "wasm32"))
    ))]
    pub(in crate::game) fn record_to_file(&mut self, path: &Path) -> Result {
        use std::io::Write;
        let run = self.recording_here()?;
        let error =
            |why: std::io::Error| Error::invalid(path.display().to_string(), why.to_string());
        let mut file = std::fs::File::create(path).map_err(error)?;
        file.write_all(STREAM).map_err(error)?;
        let mut stream = Stream {
            file,
            bytes: STREAM.len() as u64,
            admitted: None,
        };
        stream.append(&run.0)?;
        self.session.record_mut().begin(run);
        self.session.record_mut().recorded_file = Some(stream);
        Ok(())
    }

    /// Flush admitted input before a rule can hang. A cancelled restore may
    /// replace that admission at the same endpoint. An ordinary refusal ends it.
    pub(in crate::game) fn write_admission(&mut self, input: Option<&Input>) {
        if self.session.record().recording.is_none() {
            return;
        }
        #[cfg(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        ))]
        {
            let tick = self.committed_tick().saturating_add(1);
            #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
            self.session.record_mut().keep_admission(tick, input);
            if let Some(stream) = &mut self.session.record_mut().recorded_file {
                let sent = match input {
                    Some(input) => stream.begin(tick, input),
                    None => stream.refuse(tick),
                };
                if let Err(why) = sent {
                    self.end_stream(tick, &why);
                }
            }
        }
        #[cfg(not(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        )))]
        let _ = input;
    }

    #[cfg(any(
        all(thrum_play, target_os = "macos"),
        all(feature = "dev", not(target_arch = "wasm32"))
    ))]
    fn end_stream(&mut self, tick: u64, why: &Error) {
        self.session.record_mut().recorded_file = None;
        #[cfg(feature = "dev")]
        let retained = self.session.record().trace_live.is_some();
        #[cfg(not(feature = "dev"))]
        let retained = false;
        if !retained {
            self.session.record_mut().recording = None;
        }
        self.session.warnings().push(format!(
            "T0905: the recording ends before tick {tick}, and play goes on: {}",
            why.why()
        ));
    }

    /// Add a committed tick. A file that cannot take it ends there, and play goes on.
    pub(in crate::game) fn record_commit(&mut self, input: Input) {
        self.record_known(input, None);
    }

    pub(in crate::game) fn record_known(&mut self, input: Input, digest: Option<u64>) {
        let entry = Committed {
            screen_events: std::mem::take(&mut self.session.record_mut().screen_events),
            tick: self.session.world().tick(),
            digest: digest.unwrap_or_else(|| self.digest()),
            input,
            tool_hold: self.screens.active().tool_hold(),
        };
        #[cfg(any(
            all(thrum_play, target_os = "macos"),
            all(feature = "dev", not(target_arch = "wasm32"))
        ))]
        {
            let state = self.session.record_mut();
            if let Some(stream) = &mut state.recorded_file {
                #[cfg(feature = "dev")]
                let retained = state.trace_live.is_some();
                #[cfg(not(feature = "dev"))]
                let retained = false;
                if let Err(error) = stream.finish(&entry) {
                    self.end_stream(entry.tick, &error);
                }
                if !retained {
                    return;
                }
            }
        }
        #[cfg(feature = "dev")]
        let observations = entry.screen_events.len();
        #[cfg(feature = "dev")]
        let committed_digest = entry.digest;
        if let Some(recording) = &mut self.session.record_mut().recording {
            recording.0.ticks.push(entry);
        }
        #[cfg(feature = "dev")]
        self.rotate_history(observations, committed_digest);
        #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
        self.session.record_mut().keep_run();
    }
}

impl Game {
    /// Replay a file under the current rules and return the game at its ending committed tick.
    ///
    /// ```
    /// fn replay(game: thrum::Game) -> thrum::Result<thrum::TestGame> {
    ///     game.play_recording("roof.run")
    /// }
    /// ```
    /// # Errors
    /// The rules are not checkable, the file is invalid, an input is no longer compatible,
    /// or identical rules diverge from the recording.
    pub fn play_recording(self, file: impl AsRef<Path>) -> Result<TestGame> {
        self.play_run(Recording::read(file)?)
    }

    /// Replay an in-memory recording under the current rules.
    ///
    /// ```
    /// fn replay(game: thrum::Game, run: thrum::Recording) -> thrum::Result<thrum::TestGame> {
    ///     game.play_run(run)
    /// }
    /// ```
    /// # Errors
    /// The rules are not checkable, an input is no longer compatible, or identical rules diverge.
    pub fn play_run(self, run: Recording) -> Result<TestGame> {
        let mut game = self.open_recording(run)?;
        while game.session.replaying() {
            game.replay_commit()?;
        }
        game.session.resume_after_replay();
        // The tool that held the clock is gone, and the switch is the game's again.
        game.screens.active_mut().restore_tool_hold(None);
        Ok(game)
    }

    pub(in crate::game) fn open_recording(self, run: Recording) -> Result<TestGame> {
        self.open_playback(run)
    }

    #[cfg(feature = "dev")]
    pub(super) fn recording_root(
        self,
        start: Option<Start>,
        image: Option<crate::game::reload::ReloadImage>,
        compare: bool,
        initial_digest: u64,
    ) -> Result<TestGame> {
        self.replay_root(start, image, compare, initial_digest)
    }
}

/// A file opened at startup needs a fresh description. A running tool owns
/// the exact validated revision and starts an independent run from it.
pub(in crate::game) trait ReplaySource: Sized {
    fn replay_digest(&self) -> Option<&'static str>;

    fn launch_replay(
        self,
        starting: Option<crate::game::save::StartingValues>,
        seed: u64,
        entry: restart::Entry,
    ) -> Result<TestGame>;

    fn open_playback(self, Recording(mut run): Recording) -> Result<TestGame> {
        let rules = self.replay_digest().ok_or_else(unchecked)?;
        let compare = rules == run.rules;
        let first = run.initial_tick();
        let part = run.image.as_ref().and_then(|image| image.input.clone());
        let mut game = self.replay_root(
            run.start.take(),
            run.image.take(),
            compare,
            run.initial_digest,
        )?;
        game.screens.active_mut().restore_tool_hold(run.tool_hold);
        if run.sent.is_some() {
            game.session.record_mut().audience = Audience::Receiver;
        }
        let maps = &game.definition.program().input;
        let cut_off = run.cut_off;
        let playback = Playback::start(run, compare, first, part.as_ref(), maps);
        let last = playback.last_commit();
        // Keep the rules and range even when the file holds only its root.
        game.session.begin_replay(playback);
        if cut_off {
            game.session.warnings().push(format!(
                "T0904: the recording was cut off. The last verified tick is {last}. Any remaining complete input replays without a digest."
            ));
        }
        Ok(game)
    }

    fn replay_root(
        self,
        start: Option<Start>,
        image: Option<crate::game::reload::ReloadImage>,
        compare: bool,
        initial_digest: u64,
    ) -> Result<TestGame> {
        let (seed, initial_tick, starting, entry) = match (start, image) {
            (Some(start), None) => (
                start.seed,
                0,
                Some(start.starting_values),
                restart::Entry::Replay {
                    epoch: start.epoch,
                    start: start.scene,
                    restore_counts: start.tool_entry,
                    headless: start.headless_match,
                },
            ),
            (None, Some(image)) => (0, image.tick, None, restart::Entry::ReplayImage(image)),
            _ => {
                return Err(Error::invalid(
                    "recording",
                    "recording must have either a scene entry or a world image root",
                ));
            }
        };
        let game = self.launch_replay(starting, seed, entry)?;
        verify(&game, compare, initial_tick, initial_digest)?;
        Ok(game)
    }
}

impl ReplaySource for Game {
    fn replay_digest(&self) -> Option<&'static str> {
        self.__rules_digest()
    }

    fn launch_replay(
        mut self,
        starting: Option<crate::game::save::StartingValues>,
        seed: u64,
        entry: restart::Entry,
    ) -> Result<TestGame> {
        if let Some(values) = starting {
            self.description.save_setup = crate::game::save::Setup::replay(values);
        }
        let value = (self.first)();
        self.start_with_entry(value, seed, crate::game::DEFAULT_HISTORY, &entry)
    }
}

#[cfg(feature = "dev")]
impl ReplaySource for &std::sync::Arc<crate::game::host::handle::GameDefinition> {
    fn replay_digest(&self) -> Option<&'static str> {
        self.rules_digest()
    }

    fn launch_replay(
        self,
        starting: Option<crate::game::save::StartingValues>,
        seed: u64,
        entry: restart::Entry,
    ) -> Result<TestGame> {
        if self.program().epoch != entry.epoch() {
            return Err(Error::invalid(
                "recording",
                "the retained root belongs to a different digest epoch",
            ));
        }
        // Never open the live game's files from the replay. A world image
        // carries its slots, and an entry root carries its starting values.
        let launch = crate::game::host::description::Launch {
            diagnostics: crate::fault::Diagnostics::default(),
            value: self.first(),
            setup: crate::game::save::Setup::replay(starting.unwrap_or_default()),
            crew: Some(thrum_core::sim::CrewPolicy::Serial),
            // This root also serves an explicit time jump. Only open_playback
            // installs a cursor that owns the next input.
            mode: crate::game::session::SessionMode::Solo,
            #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
            trial_settings: std::collections::BTreeMap::new(),
        };
        self.start(launch, seed, crate::game::DEFAULT_HISTORY, &entry)
    }
}

impl TestGame {
    pub(in crate::game) fn replay_commit(&mut self) -> Result {
        let result = self.apply_recorded_input();
        self.session.settle_replay(&result);
        result
    }

    fn apply_recorded_input(&mut self) -> Result {
        match self.session.replay_input()? {
            Some(ReplayStep(RecordedStep::Complete(entry, compare))) => {
                self.replay_entry(entry, compare)
            }
            Some(ReplayStep(RecordedStep::LastInput(pending))) => {
                let input = pending.input.decode(self)?;
                self.step_admitted(&input)
            }
            None => Ok(()),
        }
    }

    pub(super) fn replay_entry(&mut self, entry: Committed, compare: bool) -> Result {
        if self.session.world().tick().saturating_add(1) != entry.tick {
            return Err(Error::invalid(
                "recording",
                "committed ticks are not consecutive",
            ));
        }
        let input = entry.input.decode(self)?;
        self.step_admitted(&input)?;
        self.screens.active_mut().restore_tool_hold(entry.tool_hold);
        verify(self, compare, entry.tick, entry.digest)
    }

    /// The number of commits since this world started, including ticks committed during pause.
    ///
    /// ```
    /// let game = thrum::Game::new("Ship").scene(|_: &mut thrum::Scene| {}).test()?;
    /// assert_eq!(game.committed_tick(), 0);
    /// # Ok::<(), thrum::Error>(())
    /// ```
    pub fn committed_tick(&self) -> u64 {
        self.session.world().tick()
    }
}

pub(in crate::game) fn verify(game: &TestGame, compare: bool, tick: u64, expected: u64) -> Result {
    if compare && game.digest() != expected {
        if tick == 0 {
            // No input was taken yet, so what the world is made of is not what it was.
            return Err(Error::refused(
                "T0401",
                "recording",
                "the world begins otherwise than the recorded one did",
                "A level file, a model, a setting or content was saved since. Bring back the one that it was recorded with, or record it again.",
            ));
        }
        return Err(Error::invalid(
            "recording",
            format!("digest mismatch at committed tick {tick}"),
        ));
    }
    Ok(())
}

/// The input of a recording, for a play whose world follows another seed or other settings.
#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
pub(in crate::game) struct Hands {
    start: Start,
    run: RecordedRun,
}

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
impl Hands {
    pub(in crate::game) fn read(file: &Path) -> Result<Self> {
        let Recording(mut run) = Recording::read(file)?;
        let start = run.start.take().ok_or_else(|| {
            Error::invalid(
                file.display().to_string(),
                "it starts from an image of the world, as one does that was begun part way through a play or by a playtest with settings of its own. Use one that starts with its scene, such as `thrum run --record best.thrum-rec` keeps",
            )
        })?;
        Ok(Self { start, run })
    }

    pub(in crate::game) fn epoch(&self) -> crate::ids::Epoch {
        self.start.epoch
    }

    /// The recorded entry belongs to a run. Reuse the declarations of its digest epoch.
    pub(in crate::game) fn entry(&self) -> (restart::Entry, crate::game::save::Setup) {
        let Start {
            scene,
            tool_entry,
            headless_match,
            starting_values,
            epoch,
            ..
        } = self.start.clone();
        let entry = restart::Entry::Replay {
            epoch,
            start: scene,
            restore_counts: tool_entry,
            headless: headless_match,
        };
        (entry, crate::game::save::Setup::replay(starting_values))
    }

    /// Settings and seed can differ. The action names still belong to the recording.
    pub(in crate::game) fn play(self, game: &TestGame) -> TrialInputs {
        let maps = &game.session.world().state().players.input;
        TrialInputs(Playback::start(self.run, false, 0, None, maps))
    }
}

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
pub(in crate::game) struct TrialInputs(Playback);

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
impl TrialInputs {
    /// Play the next recorded tick. False once there is none.
    pub(in crate::game) fn step(&mut self, game: &mut TestGame) -> Result<bool> {
        let Some(entry) = self.0.read_committed(game.session.world())? else {
            return Ok(false);
        };
        let input = entry.input.decode(game)?;
        let again = game
            .session
            .record()
            .recording
            .is_some()
            .then(|| Input::capture(&input))
            .transpose()?;
        if let Some(again) = &again {
            game.write_admission(Some(again));
        }
        if let Err(why) = game.step_admitted(&input) {
            if again.is_some() {
                game.write_admission(None);
            }
            return Err(why);
        }
        if let Some(again) = again {
            game.record_commit(again);
        }
        Ok(true)
    }
}

impl crate::TestSetup {
    /// Replay from the recording's entry, ignoring the test's local slot fixtures.
    ///
    /// ```
    /// fn replay(setup: thrum::TestSetup) -> thrum::Result<thrum::TestGame> {
    ///     setup.play_recording("run.thrum")
    /// }
    /// ```
    /// # Errors
    /// The file could not be read, or replay refused it.
    pub fn play_recording(self, file: impl AsRef<Path>) -> Result<TestGame> {
        self.game.play_recording(file)
    }
}
