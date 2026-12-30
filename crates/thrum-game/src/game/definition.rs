//! The validated, immutable description shared by every run of a build.

pub(super) mod capture;
#[cfg(feature = "multiplayer")]
pub(super) mod lobby;
#[cfg(feature = "multiplayer")]
pub(super) mod match_rules;
pub(super) mod players;
pub(super) mod progress;

use super::assets;
#[cfg(any(feature = "dev", feature = "multiplayer"))]
use crate::data::value::ValueRef;
use crate::scene::Program;
#[cfg(feature = "multiplayer")]
use match_rules::Multiplayer;
use players::LocalPlayers;
use std::sync::Arc;
use thrum_core::sim::TickGame;

/// Rule schedule, initial authority, and durable state declarations.
pub(super) struct WorldPlan<G: TickGame> {
    pub(super) program: Arc<Program>,
    pub(super) blueprint: thrum_core::sim::RuntimeBlueprint<G>,
    pub(super) defaults: crate::runtime::Resources,
    pub(super) persisted: Arc<[progress::Persisted]>,
    pub(super) capacity: usize,
    pub(super) captures: Vec<capture::Capture>,
    pub(super) shared_settings: Vec<crate::settings::Shared>,
}

/// The picture and sound declarations a viewer can execute.
pub(super) struct ViewPlan<F> {
    pub(super) assets: Arc<assets::Assets>,
    pub(super) local_settings: Vec<crate::settings::Local>,
    pub(super) effects: Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>>,
    pub(super) players: LocalPlayers,
    pub(super) look: crate::Look,
    pub(super) visible: bool,
    pub(super) reads_events: bool,
    /// Includes every registered scene and the globals, even before a scene is entered.
    #[cfg(any(
        feature = "sound",
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    pub(super) weather: bool,
    pub(super) schedule: F,
    /// How the interface looks.
    pub(super) theme: crate::Theme,
}

/// The build identity and pure factory for the first scene value.
pub(super) struct Build {
    /// What startup diagnostics, the loading screen and match messages call the game.
    pub(super) name: String,
    /// The line that names the game's look.
    #[cfg(feature = "dev")]
    pub(super) look_made: crate::ids::location::Made,
    pub(super) rules_digest: Option<&'static str>,
    #[cfg(feature = "dev")]
    pub(super) dev_key: Option<crate::Key>,
    #[cfg(feature = "dev")]
    pub(super) first: fn() -> ValueRef,
}

/// Slots and handshakes shared by the hosts and guests of this build.
#[cfg(feature = "multiplayer")]
pub(super) struct MatchPlan {
    pub(super) multiplayer: Option<Multiplayer>,
    pub(super) match_identity: Option<thrum_core::sim::RuleSetIdentity>,
    pub(super) lobby_start: Option<ValueRef>,
    pub(super) lobby_selector: Option<lobby::SetupSelector>,
    pub(super) lobby_checkpoint: Option<lobby::Continue>,
}

/// One immutable build. G selects the simulation callback signatures and F
/// the frame schedule. The declaration holds neither a running world nor a viewer.
pub(super) struct GameDefinition<G: TickGame, F> {
    world: WorldPlan<G>,
    views: ViewPlan<F>,
    build: Build,
    #[cfg(feature = "multiplayer")]
    network: MatchPlan,
}

impl<G: TickGame, F> GameDefinition<G, F> {
    pub(super) fn assemble(
        world: WorldPlan<G>,
        views: ViewPlan<F>,
        build: Build,
        #[cfg(feature = "multiplayer")] network: MatchPlan,
    ) -> Arc<Self> {
        Arc::new(Self {
            world,
            views,
            build,
            #[cfg(feature = "multiplayer")]
            network,
        })
    }

    pub(super) fn rule_schedule(&self) -> serde_json::Value {
        self.world.program.rule_schedule()
    }

    pub(super) fn program(&self) -> &Arc<Program> {
        &self.world.program
    }

    pub(super) fn blueprint(&self) -> &thrum_core::sim::RuntimeBlueprint<G> {
        &self.world.blueprint
    }

    pub(super) fn defaults(&self) -> crate::runtime::Resources {
        self.world.defaults.clone()
    }

    pub(super) fn persisted(&self) -> Arc<[progress::Persisted]> {
        Arc::clone(&self.world.persisted)
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_checkpoint(&self) -> Option<&lobby::Continue> {
        self.network.lobby_checkpoint.as_ref()
    }

    #[cfg(feature = "dev")]
    pub(super) fn first(&self) -> ValueRef {
        (self.build.first)()
    }

    pub(super) fn assets(&self) -> &Arc<assets::Assets> {
        &self.views.assets
    }

    #[cfg(feature = "dev")]
    pub(super) fn dev_key(&self) -> Option<crate::Key> {
        self.build.dev_key
    }

    pub(super) fn local_settings(&self) -> Vec<crate::settings::Local> {
        self.views.local_settings.clone()
    }

    pub(super) fn effects(
        &self,
    ) -> Arc<std::collections::BTreeMap<u128, thrum_schema::effect::EffectSpec>> {
        Arc::clone(&self.views.effects)
    }

    pub(super) fn players(&self) -> LocalPlayers {
        self.views.players
    }

    pub(super) fn look(&self) -> crate::Look {
        self.views.look
    }

    pub(super) fn visible(&self) -> bool {
        self.views.visible
    }

    pub(super) fn reads_events(&self) -> bool {
        self.views.reads_events
    }

    #[cfg(any(
        feature = "sound",
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    pub(super) fn weather(&self) -> bool {
        self.views.weather
    }

    pub(super) fn name(&self) -> &str {
        &self.build.name
    }

    #[cfg(feature = "dev")]
    pub(super) fn look_made(&self) -> crate::ids::location::Made {
        self.build.look_made
    }

    pub(super) fn rules_digest(&self) -> Option<&'static str> {
        self.build.rules_digest
    }

    pub(super) fn capacity(&self) -> usize {
        self.world.capacity
    }

    pub(super) fn captures(&self) -> &[capture::Capture] {
        &self.world.captures
    }

    pub(super) fn schedule(&self) -> &F {
        &self.views.schedule
    }

    pub(super) fn theme(&self) -> crate::Theme {
        self.views.theme
    }

    pub(super) fn shared_settings(&self) -> &[crate::settings::Shared] {
        &self.world.shared_settings
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn multiplayer(&self) -> Option<&Multiplayer> {
        self.network.multiplayer.as_ref()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn match_identity(&self) -> Option<thrum_core::sim::RuleSetIdentity> {
        self.network.match_identity
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_start(&self) -> Option<ValueRef> {
        self.network.lobby_start.clone()
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn lobby_selector(&self) -> Option<&lobby::SetupSelector> {
        self.network.lobby_selector.as_ref()
    }
}
