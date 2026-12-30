//! State that turns back with a world. Caches and output records have separate lifetimes.
#[cfg(feature = "dev")]
use crate::Error;
use crate::{
    Data, PhaseClock, Tick,
    data::{DataWriter, image::read_data, value::Value},
    definition::resources::Resources,
    input::orders::{PauseAsk, PauseRequest},
    player::{FIRST_SEATS, SEAT_COUNT},
    run::requests::{SceneValue, Transition},
    time::PhaseTicks,
};
use std::{
    any::{Any, TypeId},
    sync::Arc,
};
use thrum_core::profile::{StateDecodeError, StateReader};

#[derive(Clone, Default, PartialEq)]
pub(crate) struct PauseState {
    pub(crate) game_tick: u64,
    /// Who turned the switch on, while it is on.
    pub(crate) by: Option<crate::Player>,
    /// Each player whose pausing modal is open, in the order they took hold.
    pub(crate) holds: Vec<crate::Player>,
    pub(crate) waiting_joins: Vec<crate::Player>,
    /// The ticks still to stand still for a blow, after this one.
    pub(crate) still: u16,
    /// This tick stood still for a blow.
    pub(crate) stood: bool,
}

impl PauseState {
    /// Whether the rules wait in this tick, for a pause or for a blow.
    pub(crate) fn waits(&self) -> bool {
        self.on() || self.stood
    }

    /// Begin a tick that nobody paused: it stands still while any of a blow's ticks are left.
    pub(crate) fn begin_tick(&mut self) {
        self.stood = self.still > 0;
        self.still = self.still.saturating_sub(1);
    }

    /// Whether the switch is on or any player holds.
    pub(crate) fn on(&self) -> bool {
        self.by.is_some() || !self.holds.is_empty()
    }

    /// Who turned the switch on, or else the player whose modal has held longest.
    pub(crate) fn who(&self) -> Option<crate::Player> {
        self.by.or_else(|| self.holds.first().copied())
    }

    /// Who the screen sees holding the game. `tool` is where the game's own switch would be while
    /// a tool has the switch.
    pub(crate) fn shown(&self, tool: Option<bool>) -> Option<crate::Player> {
        match tool {
            None => self.who(),
            Some(true) => Some(self.by.unwrap_or(crate::Player::FIRST)),
            Some(false) => self.holds.first().copied(),
        }
    }

    /// Apply one admitted request to the record as it stands. A request that
    /// says what the record already says changes nothing.
    pub(crate) fn apply(&mut self, request: PauseRequest) {
        match request.ask {
            PauseAsk::Switch(true) => {
                self.by.get_or_insert(request.player);
            }
            PauseAsk::Switch(false) => self.by = None,
            PauseAsk::Hold(true) => {
                if !self.holds.contains(&request.player) {
                    self.holds.push(request.player);
                }
            }
            PauseAsk::Hold(false) => self.release(request.player),
        }
    }

    /// End a player's hold without its screen.
    pub(crate) fn release(&mut self, player: crate::Player) {
        self.holds.retain(|holder| *holder != player);
    }
}

/// One entry of the current scene and the clock of its active phase.
#[derive(Default, PartialEq)]
pub(crate) struct ScenePhaseState {
    pub(crate) scene: usize,
    pub(crate) scene_value: Option<SceneValue>,
    pub(crate) scene_entered: u64,
    pub(crate) scene_entry: u64,
    pub(crate) phase: Option<usize>,
    pub(crate) phase_clock: PhaseTicks,
}

/// Seat generations, sampled inputs and arrivals in admission order.
#[derive(Default, PartialEq)]
pub(crate) struct RosterState {
    pub(crate) roster: crate::player::Roster,
    pub(crate) input: crate::input::frame::Maps,
    pub(crate) away: crate::Away,
    pub(crate) entry_characters: Vec<crate::CharacterSpawned>,
}

/// The current parents and the interpolation boundary of the last commit.
#[derive(Default, PartialEq)]
pub(crate) struct TransformHierarchy {
    pub(crate) tree: Arc<crate::entity::family::Tree>,
    /// Parents on the page preceding the current interpolation boundary.
    pub(crate) tree_before: Option<Arc<crate::entity::family::Tree>>,
    pub(crate) cuts: crate::entity::family::PoseCuts,
}

/// The recipes that specify the level, their bound products and the air.
#[derive(Default, PartialEq)]
pub(crate) struct EnvironmentState {
    pub(crate) space_cell: Option<crate::CellSize>,
    pub(crate) level: Arc<crate::level::Recipe>,
    pub(crate) level_built: crate::level::Derived,
    pub(crate) space3d: bool,
    #[cfg(not(thrum_flat))]
    pub(crate) level3d: crate::level3d::Held,
    pub(crate) air: Option<crate::weather::Air>,
}
impl Clone for EnvironmentState {
    fn clone(&self) -> Self {
        let mut state = Self::default();
        state.clone_from(self);
        state
    }
    fn clone_from(&mut self, source: &Self) {
        let Self {
            space_cell,
            level,
            level_built,
            space3d,
            #[cfg(not(thrum_flat))]
            level3d,
            air,
        } = source;
        self.space_cell = *space_cell;
        self.level.clone_from(level);
        self.level_built.clone_from(level_built);
        self.space3d = *space3d;
        #[cfg(not(thrum_flat))]
        self.level3d.clone_from(level3d);
        self.air = *air;
    }
}

/// The root seed and the ordered counters of rule streams.
#[derive(Default, PartialEq)]
pub(crate) struct RandomStreams {
    pub(crate) seed: u64,
    pub(crate) random_runs: Vec<(&'static str, u64)>,
}

/// All non-column simulation state copied to history at a committed tick.
#[derive(Default, PartialEq)]
pub(crate) struct AuthorityState {
    pub(crate) restoring: Option<Arc<crate::run::assembly::Assembly>>,
    pub(crate) entry_counts: Option<EntryCounts>,
    pub(crate) resources: Resources,
    pub(crate) presentation: bool,
    pub(crate) pause: Option<PauseState>,
    pub(crate) commands: Vec<crate::input::command::Message>,
    pub(crate) offers: Arc<crate::input::offer::OfferBook>,
    pub(crate) held: Option<Transition>,
    pub(crate) next_entity: u128,
    pub(crate) stage: ScenePhaseState,
    pub(crate) players: RosterState,
    pub(crate) hierarchy: TransformHierarchy,
    pub(crate) environment: EnvironmentState,
    pub(crate) random: RandomStreams,
}

impl AuthorityState {
    pub(crate) fn seeded(seed: u64, resources: Resources) -> Self {
        Self {
            restoring: None,
            entry_counts: None,
            resources,
            presentation: false,
            pause: None,
            commands: Vec::new(),
            offers: Arc::default(),
            held: None,
            next_entity: 0,
            stage: ScenePhaseState::default(),
            players: RosterState::default(),
            hierarchy: TransformHierarchy::default(),
            environment: EnvironmentState::default(),
            random: RandomStreams {
                seed,
                random_runs: Vec::new(),
            },
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn for_controller(&self, player: crate::Player, entity: crate::Entity) -> Self {
        let mut state = Self::seeded(self.random.seed, Resources::default());
        state.stage.clone_from(&self.stage);
        state.pause.clone_from(&self.pause);
        state.environment.level.clone_from(&self.environment.level);
        state
            .environment
            .level_built
            .clone_from(&self.environment.level_built);
        #[cfg(not(thrum_flat))]
        state
            .environment
            .level3d
            .clone_from(&self.environment.level3d);
        state.players.input = self.players.input.controller(player);
        state.presentation = true;
        state.hierarchy.cuts = self.hierarchy.cuts.only(entity);
        state
    }
}

impl AuthorityState {
    /// Whether the switch or a modal holds the game. The game's clock, its devices, its menus and
    /// the sounds on entities stand still with it.
    pub(crate) fn paused(&self) -> bool {
        self.pause.as_ref().is_some_and(PauseState::on)
    }

    /// Whether the rules wait in this tick, for a pause or for a blow. What the rules moved, and
    /// every clock of theirs, stands still.
    pub(crate) fn rules_wait(&self) -> bool {
        self.pause.as_ref().is_some_and(PauseState::waits)
    }

    /// Whether the rules will wait in the next tick, unless somebody asks for something else.
    pub(crate) fn rules_wait_next(&self) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|pause| pause.on() || pause.still > 0)
    }

    /// Stand still for a blow, from the next tick on. The longest wins.
    pub(crate) fn stand_still(&mut self, ticks: u16, committed: u64) {
        if ticks == 0 {
            return;
        }
        let game_tick = self.tick_number(committed);
        let pause = self.pause.get_or_insert_with(|| PauseState {
            game_tick,
            ..PauseState::default()
        });
        pause.still = pause.still.max(ticks);
    }

    /// Whether the game would be paused once these requests are applied.
    pub(crate) fn paused_after(&self, requests: &[PauseRequest]) -> bool {
        if requests.is_empty() {
            return self.paused();
        }
        let mut pause = self.pause.clone().unwrap_or_default();
        for request in requests {
            pause.apply(*request);
        }
        pause.on()
    }

    /// Whether the world's record holds the pause for this player's modal.
    pub(crate) fn holds_pause(&self, player: crate::Player) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|pause| pause.holds.contains(&player))
    }

    pub(crate) fn tick_number(&self, committed: u64) -> u64 {
        self.pause
            .as_ref()
            .map_or(committed, |pause| pause.game_tick)
    }

    pub(crate) fn shared_resource<T: Data>(&self) -> Option<Arc<T>> {
        if let Some(scene) = &self.stage.scene_value
            && scene.0.id() == TypeId::of::<T>()
        {
            let any: Arc<dyn Any + Send + Sync> = Arc::<dyn Value>::clone(&scene.0);
            return any.downcast().ok();
        }
        self.resources.shared()
    }

    pub(crate) fn resource<T: Data>(&self) -> Option<&T> {
        self.stage
            .scene_value
            .as_ref()
            .and_then(|scene| scene.0.any().downcast_ref())
            .or_else(|| self.resources.get::<T>())
    }

    #[cfg(feature = "dev")]
    pub(crate) fn dev_resources(&self) -> impl Iterator<Item = (&dyn Value, bool)> {
        let scene = self
            .stage
            .scene_value
            .as_ref()
            .map(|scene| scene.0.as_ref());
        scene
            .into_iter()
            .map(|value| (value, true))
            .chain(self.resources.entries().filter_map(move |(value, _)| {
                scene
                    .is_none_or(|scene| scene.id() != value.id())
                    .then_some((value, false))
            }))
    }

    #[cfg(feature = "dev")]
    pub(crate) fn dev_resource(&self, name: &str) -> crate::Result<(&dyn Value, bool)> {
        let mut values = self
            .dev_resources()
            .filter(|(value, _)| crate::ids::value::names_match(value.label(), name));
        let found = values.next().ok_or_else(|| {
            let known = self.dev_resources().map(|(value, _)| value.label());
            crate::error::unknown_name("active resource", name, known)
        })?;
        if values.any(|(value, _)| value.id() != found.0.id()) {
            return Err(Error::invalid(
                name,
                "ambiguous resource, use its full name",
            ));
        }
        Ok(found)
    }

    pub(crate) fn count_random_run(&mut self, name: &str) -> u64 {
        let index = self
            .random
            .random_runs
            .binary_search_by_key(&crate::names::presented(name), |&(registered, _)| {
                crate::names::presented(registered)
            })
            .expect("registered Random function");
        let count = &mut self.random.random_runs[index].1;
        let previous = *count;
        *count = count.saturating_add(1);
        previous
    }

    pub(crate) fn clock(&self, tick: Tick) -> PhaseClock {
        PhaseClock::capture(self.stage.phase_clock, tick.rate)
    }
}

mod seat_counts;
use seat_counts::{SeatCounts, used};

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct EntryCounts {
    entity: u128,
    piece: u64,
    scene: u64,
    #[serde(with = "seat_counts")]
    stays: SeatCounts,
    /// Pieces of 3D levels. A record made before there were any holds none.
    #[serde(default)]
    piece3d: u64,
}

impl EntryCounts {
    pub(crate) fn at_entry(state: &AuthorityState) -> Self {
        Self {
            entity: state.next_entity,
            piece: state.environment.level.identity_count(),
            scene: state.stage.scene_entry,
            stays: state.players.roster.identity_counts(),
            #[cfg(not(thrum_flat))]
            piece3d: state.environment.level3d.recipe.identity_count(),
            #[cfg(thrum_flat)]
            piece3d: 0,
        }
    }

    /// Whether anybody had taken a seat past the first four.
    pub(crate) fn is_wide(&self) -> bool {
        used(&self.stays) > FIRST_SEATS
    }

    pub(crate) fn write_image(self, writer: &mut DataWriter<'_, '_>, space3d: bool) {
        let Self {
            entity,
            piece,
            scene,
            stays,
            piece3d,
        } = self;
        entity.write(writer);
        piece.write(writer);
        scene.write(writer);
        for stay in &stays[..used(&stays)] {
            stay.write(writer);
        }
        if space3d {
            piece3d.write(writer);
        }
    }

    pub(crate) fn restore(self, state: &mut AuthorityState) {
        let Self {
            entity,
            piece,
            scene,
            stays,
            #[cfg(not(thrum_flat))]
            piece3d,
            #[cfg(thrum_flat)]
                piece3d: _,
        } = self;
        state.entry_counts = Some(self);
        // Installation advances the count for the entry that is being rebuilt.
        state.stage.scene_entry = scene.saturating_sub(1);
        state.next_entity = entity;
        Arc::make_mut(&mut state.environment.level).restore_identity_count(piece);
        #[cfg(not(thrum_flat))]
        Arc::make_mut(&mut state.environment.level3d.recipe).restore_identity_count(piece3d);
        state.players.roster = crate::player::Roster::restarting(stays);
    }
}
impl EntryCounts {
    pub(crate) fn read_image(
        reader: &mut StateReader<'_>,
        space3d: bool,
        wide: bool,
    ) -> Result<Self, StateDecodeError> {
        let mut counts = Self {
            entity: read_data(reader)?,
            piece: read_data(reader)?,
            scene: read_data(reader)?,
            stays: [0; SEAT_COUNT],
            piece3d: 0,
        };
        let seats = if wide { SEAT_COUNT } else { FIRST_SEATS };
        for stay in &mut counts.stays[..seats] {
            *stay = read_data(reader)?;
        }
        if space3d {
            counts.piece3d = read_data(reader)?;
        }
        Ok(counts)
    }
}
