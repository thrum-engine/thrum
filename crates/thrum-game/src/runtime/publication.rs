//! A sealed pair of page and context. Only the producer can recycle a
//! context and only after every reader has returned it.
use super::state::{
    AuthorityState, EnvironmentState, PauseState, ScenePhaseState, TransformHierarchy,
};
use crate::{
    Data, PhaseClock, Tick, definition::resources::Resources, run::requests::SceneValue,
    time::PhaseTicks,
};
use std::sync::Arc;
/// Every non-column read made by a picture, sealed with its page. Only the
/// producer can refresh a free context. A reader never borrows the producer.
#[derive(Default)]
pub(crate) struct PublishedContext {
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    #[cfg(not(thrum_flat))]
    pub(crate) bodies: Vec<crate::ids::model::BodyPose>,
    pub(crate) resources: PublishedResources,
    pub(crate) stage: SceneHeader,
    pub(crate) players: PublishedRoster,
    pub(crate) pause: Option<PauseState>,
    pub(crate) hierarchy: TransformHierarchy,
    pub(crate) environment: EnvironmentState,
    pub(crate) offers: Arc<crate::input::offer::OfferBook>,
}

#[derive(Clone, Default)]
pub(crate) struct PublishedRoster {
    pub(crate) roster: crate::player::Roster,
    pub(crate) away: crate::Away,
}

#[derive(Default)]
pub(crate) struct PublishedResources {
    pub(crate) values: Resources,
    scene: Option<SceneValue>,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct SceneHeader {
    pub(crate) scene: usize,
    pub(crate) scene_entry: u64,
    scene_entered: u64,
    pub(crate) phase: Option<usize>,
    phase_clock: PhaseTicks,
}

#[cfg(all(
    thrum_play,
    not(thrum_flat),
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl PublishedContext {
    pub(crate) fn weather(&self) -> Option<&crate::Weather> {
        self.resources.values.get::<crate::Weather>()
    }

    /// How much of the sky is covered, and by which kind of cloud. A scene with no weather is clear.
    pub(crate) fn sky_cover(&self) -> [f32; 2] {
        self.weather().map_or([0.0; 2], crate::Weather::sky_cover)
    }
}

impl PublishedContext {
    fn refresh(&mut self, state: &AuthorityState) {
        self.resources.values.clone_from(&state.resources);
        self.resources.scene.clone_from(&state.stage.scene_value);
        let ScenePhaseState {
            scene,
            scene_entry,
            scene_entered,
            scene_value: _,
            phase,
            phase_clock,
        } = &state.stage;
        self.stage = SceneHeader {
            scene: *scene,
            scene_entry: *scene_entry,
            scene_entered: *scene_entered,
            phase: *phase,
            phase_clock: *phase_clock,
        };
        // Input maps and pending arrivals are private to the rules.
        self.players.roster.clone_from(&state.players.roster);
        self.players.away = state.players.away;
        self.pause.clone_from(&state.pause);
        self.hierarchy.clone_from(&state.hierarchy);
        self.environment.clone_from(&state.environment);
        self.offers.clone_from(&state.offers);
    }

    pub(crate) fn resource<T: Data>(&self) -> Option<&T> {
        self.resources
            .scene
            .as_ref()
            .and_then(|scene| scene.0.any().downcast_ref())
            .or_else(|| self.resources.values.get::<T>())
    }

    pub(crate) fn paused(&self) -> bool {
        self.pause.as_ref().is_some_and(PauseState::on)
    }
    pub(crate) fn rules_wait(&self) -> bool {
        self.pause.as_ref().is_some_and(PauseState::waits)
    }
    pub(crate) fn way_through(&self, alpha: f32) -> f32 {
        if self.pause.as_ref().is_some_and(|p| p.stood) {
            1.0
        } else {
            alpha
        }
    }
    pub(crate) fn shown_tick(&self, committed: u64, rate: u32) -> Tick {
        Tick {
            number: crate::TickNumber(self.pause.as_ref().map_or(committed, |p| p.game_tick)),
            rate,
            scene_entered: crate::TickNumber(self.stage.scene_entered),
            phase_time: self.stage.phase_clock.time(rate),
        }
    }
    pub(crate) fn clock(&self, tick: Tick) -> PhaseClock {
        PhaseClock::capture(self.stage.phase_clock, tick.rate)
    }

    #[cfg(any(test, feature = "dev"))]
    fn detach_owned(&self) -> Self {
        // Recreate slots, including the scene value. Even inactive slots must
        // never keep a writer's recyclable allocation alive.
        let values = self.resources.values.detached();
        Self {
            #[cfg(not(thrum_flat))]
            bodies: self.bodies.clone(),
            #[cfg(feature = "dev")]
            layers: self.layers.clone(),
            resources: PublishedResources {
                values,
                scene: self
                    .resources
                    .scene
                    .as_ref()
                    .map(|value| SceneValue(value.0.copy_arc())),
            },
            stage: self.stage,
            players: self.players.clone(),
            pause: self.pause.clone(),
            hierarchy: self.hierarchy.clone(),
            environment: self.environment.clone(),
            offers: Arc::clone(&self.offers),
        }
    }
}

#[derive(Clone)]
pub(crate) struct PublishedWorld {
    pub(crate) page: Arc<thrum_core::sim::PublicationPage>,
    pub(crate) context: Arc<PublishedContext>,
    pub(crate) confirmed_context: Option<Arc<PublishedContext>>,
}

impl PublishedWorld {
    #[cfg(any(test, feature = "dev"))]
    pub(crate) fn detach_owned(&self) -> Self {
        Self {
            page: Arc::new(self.page.detach_owned()),
            context: Arc::new(self.context.detach_owned()),
            confirmed_context: self
                .confirmed_context
                .as_ref()
                .map(|c| Arc::new(c.detach_owned())),
        }
    }
}

/// A free context is filled in place. The number in use is bounded by the
/// page leases, plus the optional last confirmed picture of a guest.
#[derive(Default)]
pub(super) struct ContextPool(Vec<Arc<PublishedContext>>);

impl ContextPool {
    pub(super) fn seal(
        &mut self,
        state: &AuthorityState,
        collect: impl FnOnce(&mut PublishedContext),
    ) -> Arc<PublishedContext> {
        let slot = if let Some(i) = crate::definition::resources::unobserved(self.0.iter_mut()) {
            &mut self.0[i]
        } else {
            self.0.push(Arc::default());
            self.0.last_mut().expect("a new context")
        };
        let context = Arc::get_mut(slot).expect("no reader");
        context.refresh(state);
        #[cfg(feature = "dev")]
        {
            context.layers = crate::ids::layer::LayerNames::default();
        }
        #[cfg(not(thrum_flat))]
        context.bodies.clear();
        collect(context);
        Arc::clone(slot)
    }
}
