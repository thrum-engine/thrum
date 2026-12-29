//! The validated, immutable description shared by every run of a build.

#[cfg(not(thrum_flat))]
use super::{Art, assets};
use super::{LocalPlayers, save, screen};
#[cfg(feature = "multiplayer")]
use super::{Multiplayer, multiplayer};
#[cfg(feature = "multiplayer")]
use crate::data::value::ValueRef;
use crate::{frame::FrameTable, runtime::Authority, scene::Program};
use std::sync::Arc;

mod compile;

/// Validated declarations and stateless callbacks shared by runs of one installed game.
pub(super) struct GameDefinition {
    program: Arc<Program>,
    blueprint: thrum_core::sim::RuntimeBlueprint<Authority>,
    defaults: crate::runtime::Resources,
    persisted: Arc<[save::Persisted]>,
    #[cfg(feature = "multiplayer")]
    lobby_checkpoint: Option<multiplayer::lobby::Continue>,
    #[cfg(not(thrum_flat))]
    assets: assets::Assets,
    #[cfg(feature = "dev")]
    dev_key: Option<crate::Key>,
    local_settings: Vec<crate::settings::Local>,
    effects: Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>>,
    players: LocalPlayers,
    look: crate::Look,
    visible: bool,
    reads_events: bool,
    /// Includes every registered scene and the globals, even before a scene is entered.
    #[cfg(any(
        feature = "sound",
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    weather: bool,
    #[cfg(not(thrum_flat))]
    art: Art,
    /// What startup diagnostics, the loading screen and match messages call the game.
    name: String,
    /// The line that names the game's look.
    #[cfg(feature = "dev")]
    look_made: crate::ids::location::Made,
    rules_digest: Option<&'static str>,
    /// Entry points for this build, including the files a listener can load.
    #[cfg(any(
        feature = "sound",
        all(
            feature = "dev",
            thrum_play,
            any(target_os = "macos", target_arch = "wasm32")
        )
    ))]
    rules_module: Option<super::RulesModule>,
    capacity: usize,
    captures: Vec<save::Capture>,
    frames: FrameTable,
    views: Vec<screen::SceneView>,
    /// How the interface looks.
    theme: crate::Theme,
    shared_settings: Vec<crate::settings::Shared>,
    #[cfg(feature = "multiplayer")]
    multiplayer: Option<Multiplayer>,
    #[cfg(feature = "multiplayer")]
    match_identity: Option<thrum_core::sim::RuleSetIdentity>,
    #[cfg(feature = "multiplayer")]
    lobby_start: Option<ValueRef>,
    #[cfg(feature = "multiplayer")]
    lobby_selector: Option<multiplayer::lobby::SetupSelector>,
}

impl GameDefinition {
    pub(super) fn rule_schedule(&self) -> serde_json::Value {
        self.program.rule_schedule()
    }

    pub(super) fn program(&self) -> &Arc<Program> {
        &self.program
    }

    pub(super) fn blueprint(&self) -> &thrum_core::sim::RuntimeBlueprint<Authority> {
        &self.blueprint
    }

    pub(super) fn defaults(&self) -> crate::runtime::Resources {
        self.defaults.clone()
    }

    pub(super) fn persisted(&self) -> Arc<[save::Persisted]> {
        Arc::clone(&self.persisted)
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_checkpoint(&self) -> Option<&multiplayer::lobby::Continue> {
        self.lobby_checkpoint.as_ref()
    }

    #[cfg(not(thrum_flat))]
    pub(super) fn assets(&self) -> &assets::Assets {
        &self.assets
    }

    #[cfg(feature = "dev")]
    pub(super) fn dev_key(&self) -> Option<crate::Key> {
        self.dev_key
    }

    pub(super) fn local_settings(&self) -> Vec<crate::settings::Local> {
        self.local_settings.clone()
    }

    pub(super) fn effects(
        &self,
    ) -> Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>> {
        Arc::clone(&self.effects)
    }

    pub(super) fn players(&self) -> LocalPlayers {
        self.players
    }

    pub(super) fn look(&self) -> crate::Look {
        self.look
    }

    pub(super) fn visible(&self) -> bool {
        self.visible
    }

    pub(super) fn reads_events(&self) -> bool {
        self.reads_events
    }

    #[cfg(any(
        feature = "sound",
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    pub(super) fn weather(&self) -> bool {
        self.weather
    }

    #[cfg(not(thrum_flat))]
    pub(super) fn art(&self) -> Art {
        self.art
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    #[cfg(feature = "dev")]
    pub(super) fn look_made(&self) -> crate::ids::location::Made {
        self.look_made
    }

    pub(super) fn rules_digest(&self) -> Option<&'static str> {
        self.rules_digest
    }

    #[cfg(any(
        feature = "sound",
        all(
            feature = "dev",
            thrum_play,
            any(target_os = "macos", target_arch = "wasm32")
        )
    ))]
    pub(super) fn rules_module(&self) -> Option<super::RulesModule> {
        self.rules_module
    }

    pub(super) fn capacity(&self) -> usize {
        self.capacity
    }

    pub(super) fn captures(&self) -> &[save::Capture] {
        &self.captures
    }

    pub(super) fn frames(&self) -> &FrameTable {
        &self.frames
    }

    pub(super) fn views(&self) -> &[screen::SceneView] {
        &self.views
    }

    pub(super) fn theme(&self) -> crate::Theme {
        self.theme
    }

    pub(super) fn shared_settings(&self) -> &[crate::settings::Shared] {
        &self.shared_settings
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn multiplayer(&self) -> Option<&Multiplayer> {
        self.multiplayer.as_ref()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn match_identity(&self) -> Option<thrum_core::sim::RuleSetIdentity> {
        self.match_identity
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_start(&self) -> Option<ValueRef> {
        self.lobby_start.clone()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_selector(&self) -> Option<&multiplayer::lobby::SetupSelector> {
        self.lobby_selector.as_ref()
    }
}
