//! The bounded input admitted to a tick and retained for its replay.
use crate::player::{RosterChange, SEAT_COUNT};
#[derive(Default)]
pub(crate) struct TickInputs {
    pub(crate) settings: Vec<crate::data::value::ValueRef>,
    #[cfg(feature = "dev")]
    pub(crate) edit: Option<crate::runtime::WorldEdit>,
    #[cfg(feature = "dev")]
    pub(crate) recorded_edit: Option<crate::game::recording::DevEdit>,
    #[cfg(feature = "dev")]
    pub(crate) time_step: bool,
    /// Pause requests in the order admitted, each applied to the record as it stands.
    pub(crate) pause: Vec<crate::runtime::PauseRequest>,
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
    pub(crate) frames: Box<[crate::input::frame::OfferedFrame; SEAT_COUNT]>,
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
        self.pause.clone_from(&source.pause);
        self.settings.clone_from(&source.settings);
        #[cfg(feature = "dev")]
        {
            self.edit.clone_from(&source.edit);
            self.recorded_edit.clone_from(&source.recorded_edit);
            self.time_step = source.time_step;
        }
        self.scene.clone_from(&source.scene);
        self.restore.clone_from(&source.restore);
        self.cancel_restore = source.cancel_restore;
        #[cfg(feature = "multiplayer")]
        {
            self.lobby_continue = source.lobby_continue;
            self.profile.clone_from(&source.profile);
        }
        self.commands.clone_from(&source.commands);
        self.replies.clone_from(&source.replies);
        self.roster.clone_from(&source.roster);
        self.frames.copy_from_slice(source.frames.as_slice());
    }
}
