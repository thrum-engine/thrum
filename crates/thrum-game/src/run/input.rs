//! The bounded input admitted to a tick and retained for its replay.
use crate::input::frame::OfferedFrame;
#[cfg(feature = "dev")]
mod edit;
use crate::player::{RosterChange, SEAT_COUNT};
#[cfg(feature = "dev")]
pub(crate) use edit::WorldEdit;

pub(crate) struct TickInputs {
    pub(crate) settings: Vec<crate::data::value::ValueRef>,
    #[cfg(feature = "dev")]
    pub(crate) edit: Option<WorldEdit>,
    #[cfg(feature = "dev")]
    pub(crate) recorded_edit: Option<crate::input::orders::DevEdit>,
    #[cfg(feature = "dev")]
    pub(crate) time_step: bool,
    /// Pause requests in the order admitted, each applied to the record as it stands.
    pub(crate) pause: Vec<crate::input::orders::PauseRequest>,
    pub(crate) scene: Option<crate::data::value::ValueRef>,
    pub(crate) restore: Option<crate::input::orders::RestorePiece>,
    pub(crate) cancel_restore: bool,
    #[cfg(feature = "multiplayer")]
    pub(crate) lobby_continue: bool,
    #[cfg(feature = "multiplayer")]
    pub(crate) profile: crate::input::profile::Input,
    pub(crate) commands: Vec<crate::input::command::Message>,
    pub(crate) replies: Vec<crate::input::offer::Reply>,
    pub(crate) roster: Vec<RosterChange>,
    pub(crate) frames: Box<[OfferedFrame; SEAT_COUNT]>,
}

impl Default for TickInputs {
    fn default() -> Self {
        Self::from_frames(Box::new([OfferedFrame::Neutral; SEAT_COUNT]))
    }
}

/// A fresh sampled frame has no outstanding requests. Prediction and
/// authority must start from the same empty set before applying orders.
impl TickInputs {
    /// Exploration can return to a kept world many times. Keep the frame
    /// allocation and queue capacity while dropping the previous attempt.
    pub(crate) fn discard_staged(&mut self) {
        let Self {
            frames,
            settings,
            #[cfg(feature = "dev")]
            edit,
            #[cfg(feature = "dev")]
            recorded_edit,
            #[cfg(feature = "dev")]
            time_step,
            pause,
            scene,
            restore,
            cancel_restore,
            #[cfg(feature = "multiplayer")]
            lobby_continue,
            #[cfg(feature = "multiplayer")]
            profile,
            commands,
            replies,
            roster,
        } = self;
        frames.fill(OfferedFrame::Neutral);
        settings.clear();
        #[cfg(feature = "dev")]
        {
            *edit = None;
            *recorded_edit = None;
            *time_step = false;
        }
        pause.clear();
        *scene = None;
        *restore = None;
        *cancel_restore = false;
        #[cfg(feature = "multiplayer")]
        {
            *lobby_continue = false;
            *profile = crate::input::profile::Input::default();
        }
        commands.clear();
        replies.clear();
        roster.clear();
    }

    pub(crate) fn from_frames(frames: Box<[OfferedFrame; SEAT_COUNT]>) -> Self {
        Self {
            frames,
            settings: Vec::new(),
            #[cfg(feature = "dev")]
            edit: None,
            #[cfg(feature = "dev")]
            recorded_edit: None,
            #[cfg(feature = "dev")]
            time_step: false,
            pause: Vec::new(),
            scene: None,
            restore: None,
            cancel_restore: false,
            #[cfg(feature = "multiplayer")]
            lobby_continue: false,
            #[cfg(feature = "multiplayer")]
            profile: crate::input::profile::Input::default(),
            commands: Vec::new(),
            replies: Vec::new(),
            roster: Vec::new(),
        }
    }
}

pub(crate) struct AdmittedInput<'a>(&'a TickInputs);

impl<'a> AdmittedInput<'a> {
    pub(crate) fn check(input: &'a TickInputs) -> crate::Result<Self> {
        if input.pause.len() > TickInputs::MAX_PAUSES
            || input.commands.len() > TickInputs::MAX_COMMANDS
        {
            return Err(crate::Error::invalid(
                "tick input",
                "too many pause or command requests for one tick",
            ));
        }
        // OfferedFrame already bounds each encoded action to ACTION_BYTES.
        Ok(Self(input))
    }

    pub(crate) fn value(self) -> &'a TickInputs {
        self.0
    }
}

impl TickInputs {
    pub(crate) const MAX_PAUSES: usize = 4 * SEAT_COUNT;
    pub(crate) const MAX_COMMANDS: usize = 8 * SEAT_COUNT;

    /// Whether it has something for the rules that run in a pause.
    pub(crate) fn admits_in_a_pause(&self) -> bool {
        !self.pause.is_empty()
            || self.scene.is_some()
            || !self.commands.is_empty()
            || !self.replies.is_empty()
            || !self.roster.is_empty()
            || self.admits_settings_or_edit()
    }

    pub(crate) fn admits_settings_or_edit(&self) -> bool {
        #[cfg(feature = "dev")]
        if self.edit.is_some() {
            return true;
        }
        !self.settings.is_empty()
    }
}

impl Clone for TickInputs {
    fn clone(&self) -> Self {
        Self {
            settings: self.settings.clone(),
            #[cfg(feature = "dev")]
            edit: self.edit.clone(),
            #[cfg(feature = "dev")]
            recorded_edit: self.recorded_edit.clone(),
            #[cfg(feature = "dev")]
            time_step: self.time_step,
            pause: self.pause.clone(),
            scene: self.scene.clone(),
            restore: self.restore.clone(),
            cancel_restore: self.cancel_restore,
            #[cfg(feature = "multiplayer")]
            lobby_continue: self.lobby_continue,
            #[cfg(feature = "multiplayer")]
            profile: self.profile.clone(),
            commands: self.commands.clone(),
            replies: self.replies.clone(),
            roster: self.roster.clone(),
            frames: self.frames.clone(),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let Self {
            frames,
            settings,
            #[cfg(feature = "dev")]
            edit,
            #[cfg(feature = "dev")]
            recorded_edit,
            #[cfg(feature = "dev")]
            time_step,
            pause,
            scene,
            restore,
            cancel_restore,
            #[cfg(feature = "multiplayer")]
            lobby_continue,
            #[cfg(feature = "multiplayer")]
            profile,
            commands,
            replies,
            roster,
        } = source;
        self.pause.clone_from(pause);
        self.settings.clone_from(settings);
        #[cfg(feature = "dev")]
        {
            self.edit.clone_from(edit);
            self.recorded_edit.clone_from(recorded_edit);
            self.time_step = *time_step;
        }
        self.scene.clone_from(scene);
        self.restore.clone_from(restore);
        self.cancel_restore = *cancel_restore;
        #[cfg(feature = "multiplayer")]
        {
            self.lobby_continue = *lobby_continue;
            self.profile.clone_from(profile);
        }
        self.commands.clone_from(commands);
        self.replies.clone_from(replies);
        self.roster.clone_from(roster);
        self.frames.copy_from_slice(frames.as_slice());
    }
}
