//! Where a player's bindings and look settings are kept on this machine.

use super::TestGame;
use crate::{frame::pad::Remap, save::file::KeptFile};

/// The slot that keeps them in a browser.
#[cfg(all(thrum_play, target_arch = "wasm32"))]
pub(crate) const SLOT: crate::Slot = crate::Slot::new("thrum-bindings");

#[cfg(any(test, all(thrum_play, any(target_os = "macos", target_os = "ios"))))]
impl super::Game {
    /// Have the world begin with the options a player keeps in a folder.
    pub(crate) fn begin_with_choices_in(&mut self, folder: &std::path::Path) {
        self.begin_with(&KeptFile::at(folder.join("settings.json")));
    }
}

impl TestGame {
    /// Keep what a player chose on this machine in its folder, and take up what that holds: the bindings and
    /// the local settings.
    #[cfg(any(test, all(thrum_play, any(target_os = "macos", target_os = "ios"))))]
    pub(crate) fn use_choices_in(&mut self, folder: &std::path::Path) -> crate::Result {
        self.use_bindings(KeptFile::at(folder.join("bindings.json")));
        self.use_settings(KeptFile::at(folder.join("settings.json")))
    }

    /// Keep this player's bindings in a file, and take up what it holds.
    pub(crate) fn use_bindings(&mut self, file: KeptFile) {
        let held = file
            .read()
            .and_then(|bytes| bytes.as_deref().map(Remap::decode).transpose());
        match held {
            Ok(Some(remap)) => {
                *self
                    .screens
                    .active_mut()
                    .primary_mut()
                    .input
                    .remap
                    .get_mut() = remap;
            }
            Ok(None) => {}
            Err(error) => {
                let kept = file.keep_aside();
                self.session.warnings().push(format!(
                    "T0315: controls: this game cannot read what is kept, so it uses its own: {}. It is kept as {kept} when a control is next changed.",
                    error.why()
                ));
            }
        }
        self.session.services_mut().bindings_store = file;
    }

    /// Take over the controls and local settings of the build this one replaces, as they are now, and the files
    /// that keep them.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(super) fn carry_choices(&mut self, from: &mut Self) {
        self.screens.active_mut().primary_mut().input.remap =
            std::mem::take(&mut from.screens.active_mut().primary_mut().input.remap);
        self.session.services_mut().bindings_store =
            std::mem::take(&mut from.session.services_mut().bindings_store);
        if let Err(error) = self.carry_settings(from) {
            self.session
                .warnings()
                .push(format!("T0316: settings could not be kept: {error}."));
        }
    }

    /// Write the bindings when a frame function changed them.
    pub(super) fn persist_bindings(&mut self) {
        let input = &mut self.screens.active_mut().primary_mut().input;
        let remap = input.remap.get_mut();
        if std::mem::take(&mut remap.changed) {
            self.session
                .services_mut()
                .bindings_store
                .write(remap.encode());
            // The controls are this machine's, so everybody at it has them.
            for friend in &mut input.friends {
                let own = friend.input.remap.get_mut();
                let pulses = std::mem::take(&mut own.rumble);
                *own = remap.shared();
                own.rumble = pulses;
            }
        }
        if let Some(why) = self.session.services().bindings_store.failure() {
            self.session
                .warnings()
                .push(format!("T0316: controls could not be kept: {why}."));
        }
    }
}

#[cfg(test)]
mod tests;
