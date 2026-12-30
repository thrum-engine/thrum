//! One session retains the admitted input and the evidence of its outcome.
use super::Recording;
use crate::game::{observation, recording, session::handoff::ReloadImage};

/// The recording and playback cursors for one branch of this run.
pub(in crate::game) struct RecordingState {
    /// The active native tool session's own crash-recovery directory.
    #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
    recovery: Option<recording::kept::Recovery>,
    pub(in crate::game) displaced: recording::Displaced,
    #[cfg(feature = "dev")]
    pub(in crate::game) trace_live: Option<Box<recording::live::Live>>,
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(in crate::game) trace_session: Option<recording::trace::Session>,
    pub(in crate::game) screen_events: Vec<observation::Observation>,
    pub(in crate::game) recording: Option<Recording>,
    /// Changes made to the world between ticks, which are no input of a recording.
    #[cfg(feature = "dev")]
    pub(in crate::game) edits: u64,
    #[cfg(any(
        all(thrum_play, target_os = "macos"),
        all(feature = "dev", not(target_arch = "wasm32"))
    ))]
    pub(in crate::game) recorded_file: Option<recording::Stream>,
    /// Who a recorded play is shown to.
    pub(in crate::game) audience: recording::Audience,
    #[cfg(feature = "dev")]
    pub(in crate::game) carried: Option<recording::carried::Carried>,
    pub(in crate::game) initial_digest: Option<u64>,
    pub(in crate::game) initial_entry: Option<recording::Start>,
    pub(in crate::game) initial_image: Option<ReloadImage>,
}

impl RecordingState {
    /// Replace the current history only after creating the new header succeeded.
    pub(in crate::game) fn begin(&mut self, run: Recording) {
        self.screen_events.clear();
        self.displaced.clear();
        self.recording = Some(run);
    }
}

impl RecordingState {
    pub(in crate::game) fn new(
        initial_entry: Option<recording::Start>,
        initial_image: Option<ReloadImage>,
    ) -> Self {
        Self {
            #[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
            recovery: None,
            displaced: recording::Displaced::default(),
            #[cfg(feature = "dev")]
            trace_live: None,
            #[cfg(all(
                feature = "dev",
                thrum_ui,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            trace_session: None,
            screen_events: Vec::new(),
            recording: None,
            #[cfg(feature = "dev")]
            edits: 0,
            #[cfg(any(
                all(thrum_play, target_os = "macos"),
                all(feature = "dev", not(target_arch = "wasm32"))
            ))]
            recorded_file: None,
            audience: recording::Audience::Maker,
            #[cfg(feature = "dev")]
            carried: None,
            initial_digest: None,
            initial_entry,
            initial_image,
        }
    }
}
#[cfg(feature = "dev")]
impl RecordingState {
    pub(in crate::game) fn has_waiting_edit(&self) -> bool {
        self.carried
            .as_ref()
            .is_some_and(|turn| turn.waiting_edit.is_some())
    }

    pub(in crate::game) fn hold_edit(&mut self, edit: recording::DevEdit) {
        let turn = self.carried.as_mut().expect("a held turn");
        debug_assert!(turn.waiting_edit.is_none());
        turn.waiting_edit = Some(edit);
    }
}

#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
impl RecordingState {
    pub(in crate::game) fn keep_in(&mut self, place: Option<std::path::PathBuf>) {
        self.recovery = place.map(recording::kept::Recovery::new);
    }

    /// The candidate had no claim on the current recovery file before admission.
    pub(in crate::game) fn take_recovery(&mut self, current: &mut Self) {
        self.recovery = current.recovery.take();
        self.replace_recovery();
    }

    pub(in crate::game) fn keep_admission(&mut self, tick: u64, input: Option<&recording::Input>) {
        if self.trace_live.is_some()
            && let (Some(writer), Some(run)) = (&mut self.recovery, &self.recording)
        {
            writer.admit(tick, input, run);
        }
    }

    pub(in crate::game) fn keep_run(&mut self) {
        if self.trace_live.is_some()
            && let (Some(writer), Some(run)) = (&mut self.recovery, &self.recording)
        {
            writer.commit(run);
        }
    }

    pub(in crate::game) fn replace_recovery(&mut self) {
        if let Some(writer) = &mut self.recovery {
            writer.reset();
        }
        self.keep_run();
    }
}
