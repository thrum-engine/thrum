//! The validated, immutable description shared by every run of a build.

#[cfg(feature = "multiplayer")]
pub(super) mod lobby;
#[cfg(feature = "multiplayer")]
pub(super) mod match_rules;
pub(super) mod players;
pub(super) mod progress;

use super::assets;
#[cfg(any(feature = "dev", feature = "multiplayer"))]
use crate::data::value::ValueRef;
#[cfg(feature = "multiplayer")]
use match_rules::Multiplayer;
use players::LocalPlayers;
use std::sync::Arc;
use thrum_core::sim::TickGame;

/// Rule schedule, initial authority, and durable state declarations.
pub(super) struct WorldPlan<G: TickGame, P, C> {
    pub(super) program: Arc<P>,
    pub(super) blueprint: thrum_core::sim::RuntimeBlueprint<G>,
    pub(super) defaults: crate::definition::resources::Resources,
    pub(super) persisted: Arc<[progress::Persisted]>,
    pub(super) capacity: usize,
    pub(super) captures: Vec<C>,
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

/// One immutable build. G selects the simulation, F the frame schedule,
/// P the rule program and C its capture callbacks. Each run borrows the
/// same schedules, while its scratch and history stay with the run.
pub(super) struct GameDefinition<G: TickGame, F, P, C> {
    world: WorldPlan<G, P, C>,
    views: ViewPlan<F>,
    build: Build,
    #[cfg(feature = "multiplayer")]
    network: MatchPlan,
}

impl<G: TickGame, F, S, C> GameDefinition<G, F, crate::definition::program::Program<S>, C> {
    pub(super) fn shared_settings(&self) -> &[crate::settings::Shared] {
        self.program().shared_settings.ordered()
    }
}

impl<G: TickGame, F, P, C> GameDefinition<G, F, P, C> {
    pub(super) fn assemble(
        world: WorldPlan<G, P, C>,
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

    pub(super) fn program(&self) -> &Arc<P> {
        &self.world.program
    }

    pub(super) fn blueprint(&self) -> &thrum_core::sim::RuntimeBlueprint<G> {
        &self.world.blueprint
    }

    pub(super) fn defaults(&self) -> crate::definition::resources::Resources {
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

    pub(super) fn captures(&self) -> &[C] {
        &self.world.captures
    }

    pub(super) fn schedule(&self) -> &F {
        &self.views.schedule
    }

    pub(super) fn theme(&self) -> crate::Theme {
        self.views.theme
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
