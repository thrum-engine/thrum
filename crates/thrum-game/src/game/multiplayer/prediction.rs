pub(crate) mod births;
mod controller;
pub(in crate::game::multiplayer) use controller::ControllerRules;
mod emissions;
pub(crate) mod told;
pub(crate) mod whole;
use crate::runtime::EmissionRange;
pub(crate) use emissions::{Happened, ScreenEmissions};
pub(crate) mod presentation;
pub(crate) use presentation::Presentation;

use std::{any::TypeId, collections::VecDeque, sync::Arc};

use thrum_network::session::{Client, ControllerInput, PredictedController, World};

use super::world::MatchWorld;
use crate::{
    Data, Entity, Player, PlayerStatus,
    input::frame::session::{Sample, Wire, admitted},
    runtime::{AuthorityState, Resources, ValueRef},
};

#[derive(Clone, Default)]
pub(crate) struct Columns(Vec<(TypeId, Option<ValueRef>)>);

impl Columns {
    pub(crate) fn get<T: Data>(&self) -> Option<&T> {
        self.0
            .iter()
            .find_map(|(_, column)| column.as_ref()?.any().downcast_ref())
    }

    pub(crate) fn set<T: Data>(&mut self, value: T) {
        let (_, column) = self
            .0
            .iter_mut()
            .find(|(kind, _)| *kind == TypeId::of::<T>())
            .expect("declared controller column");
        *column = Some(Arc::new(value));
    }

    fn matches(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .zip(&other.0)
                .all(|((first, a), (second, b))| {
                    first == second
                        && match (a, b) {
                            (Some(a), Some(b)) => a.equals(b.as_ref()),
                            (None, None) => true,
                            _ => false,
                        }
                })
    }
}

/// One local character and the read state of its registered control lines.
/// It cannot reach the authoritative world, its slots, or its other rows.
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub(crate) tick: u64,
    pub(crate) entity: Entity,
    pub(crate) player: Player,
    pub(crate) state: AuthorityState,
    pub(crate) columns: Columns,
    pub(crate) resources: Arc<Resources>,
    pub(super) failed: bool,
    pub(crate) emissions: EventHistory,
}

#[derive(Clone, Default)]
pub(crate) struct EventHistory(VecDeque<Arc<emissions::Batch>>);

impl EventHistory {
    pub(super) fn display(&self, screen: &mut ScreenEmissions, confirmed: u64) {
        screen.predict(&self.0, confirmed);
    }

    pub(crate) fn record(
        &mut self,
        tick: u64,
        span: u64,
        events: crate::runtime::EventBuffers,
        ranges: Vec<EmissionRange>,
        answers: Vec<crate::runtime::Answer>,
    ) {
        self.0
            .retain(|batch| batch.tick.saturating_add(span) > tick);
        if !ranges.is_empty() {
            self.0.push_back(Arc::new(emissions::Batch {
                tick,
                events,
                ranges,
                answers,
            }));
        }
    }
}

pub(super) enum Controller {}

pub(super) type Replica = Client<MatchWorld, Wire, Controller>;

pub(super) fn connect(world: MatchWorld, link: thrum_transport::Link, now: u64) -> Replica {
    let wire = world.wire();
    let rules = world.controller_rules.clone().map(|controller| Rules {
        controller,
        #[cfg(feature = "dev")]
        diagnostics: world.game.session.diagnostics().clone(),
    });
    Replica::with_controller(world, wire, link, now, None, rules)
}

/// Prediction borrows the session's diagnostic output, not its world.
#[derive(Clone)]
pub(crate) struct Rules {
    controller: Arc<ControllerRules>,
    #[cfg(feature = "dev")]
    diagnostics: crate::fault::Diagnostics,
}

impl PredictedController<MatchWorld> for Controller {
    type State = Snapshot;
    type Rules = Rules;

    fn read(world: &MatchWorld, slot: usize) -> Option<Snapshot> {
        let game = &world.game;
        let confirmed = game.session.world().state();
        let occupant = confirmed.players.roster.occupant(slot)?;
        let entity = occupant
            .character
            .filter(|_| occupant.status == PlayerStatus::Here)?;
        let handle = game.session.world().runtime().handle(entity.stable())?;
        let reads = world
            .controller_rules
            .as_ref()?
            .reads(confirmed.stage.scene);
        let bindings = game.session.world().authority().bindings();
        let view = game.session.world().read();
        let columns = Columns(
            reads
                .columns
                .iter()
                .map(|column| (column.type_id, (column.keep)(bindings, &view, handle)))
                .collect(),
        );
        let state = confirmed.for_controller(occupant.player, entity);
        let mut resources = Resources::default();
        for kind in &reads.resources {
            if let Some(value) = confirmed.resources.value(*kind) {
                resources.install(value, false);
            }
        }
        let player = occupant.player;
        Some(Snapshot {
            tick: world.tick(),
            entity,
            player,
            state,
            columns,
            resources: Arc::new(resources),
            failed: false,
            emissions: EventHistory::default(),
        })
    }

    fn step(
        mut snapshot: Snapshot,
        input: ControllerInput<'_, Sample>,
        rules: &Self::Rules,
    ) -> Snapshot {
        snapshot.tick += 1;
        if !snapshot.state.paused()
            && let Some(pause) = &mut snapshot.state.pause
        {
            pause.begin_tick();
        }
        if !snapshot.state.rules_wait() {
            if let Some(pause) = &mut snapshot.state.pause {
                pause.game_tick += 1;
            }
            if snapshot.state.stage.phase.is_some() {
                snapshot.state.stage.phase_clock.advance();
            }
            // A control rule that reads the wind must read what the host's will.
            if snapshot.resources.get::<crate::Weather>().is_some() {
                let resources = Arc::make_mut(&mut snapshot.resources);
                crate::weather::step(resources);
            }
            snapshot.state.players.input.admit(
                snapshot.player,
                &admitted(input.axes, input.actions),
                false,
            );
        }
        if !snapshot.failed {
            #[cfg(feature = "dev")]
            let _silent = rules.diagnostics.silent();
            snapshot.failed = rules.controller.step(&mut snapshot).is_err();
        }
        snapshot
    }

    fn same_bits(first: &Snapshot, second: &Snapshot) -> bool {
        let a = &first.state;
        let b = &second.state;
        #[cfg(not(thrum_flat))]
        if !a.environment.level3d.same(&b.environment.level3d) {
            return false;
        }
        !first.failed
            && !second.failed
            && first.tick == second.tick
            && first.player == second.player
            && first.entity == second.entity
            && first.columns.matches(&second.columns)
            && a.stage.scene == b.stage.scene
            && a.stage.scene_value == b.stage.scene_value
            && a.stage.scene_entry == b.stage.scene_entry
            && a.stage.scene_entered == b.stage.scene_entered
            && a.stage.phase == b.stage.phase
            && a.stage.phase_clock.same_encoding(&b.stage.phase_clock)
            && a.pause == b.pause
            && a.random.seed == b.random.seed
            && (Arc::ptr_eq(&first.resources, &second.resources)
                || first.resources == second.resources)
            && a.players
                .input
                .controller_matches(&b.players.input, first.player.seat())
            && (Arc::ptr_eq(&a.environment.level, &b.environment.level)
                || a.environment.level.same_recipe(&b.environment.level))
    }
}

mod sealed {
    pub trait Pose {}
    impl Pose for crate::Pose2d {}
    impl Pose for crate::Pose3d {}
}

/// A 2D or 3D pose read from a match picture.
pub trait MatchPose: sealed::Pose + Sized {
    /// Read the shown endpoint of this entity.
    ///
    /// # Errors
    /// The entity does not have a transform of the requested dimension.
    ///
    /// ```
    /// use thrum::{Entity, MatchPose, Pose2d, TestGame};
    /// fn pose(game: &TestGame, hero: Entity) -> thrum::Result<Pose2d> {
    ///     Pose2d::read(game, hero)
    /// }
    /// ```
    fn read(game: &crate::TestGame, entity: Entity) -> crate::Result<Self>;
}

macro_rules! shown_pose {
    ($pose:ident, $transform:ident) => {
        impl MatchPose for crate::$pose {
            fn read(game: &crate::TestGame, entity: Entity) -> crate::Result<Self> {
                game.get::<crate::$transform>(entity)?;
                let live = "an entity with a transform is alive";
                let handle = game
                    .session
                    .world()
                    .runtime()
                    .handle(entity.stable())
                    .expect(live);
                let whole = &game.screens.active().primary().prediction.whole;
                if whole.on()
                    && let Some(page) = game.session.world().latest()
                    && page.id().tick == game.session.world().tick()
                {
                    // A page holds what its pictures draw, and a game can draw nothing that has a place.
                    let showing = game.standing(&page).showing(whole.alpha(), None);
                    if let Some(stood) = showing.place::<crate::$transform>(handle, entity) {
                        return Ok(stood.pose);
                    }
                }
                // This reads the committed world, which can be ahead of the last page.
                let showing = game.committed().showing(1.0, None);
                let stood = showing.place::<crate::$transform>(handle, entity);
                Ok(stood.expect(live).pose)
            }
        }
    };
}

shown_pose!(Pose2d, Transform2d);
shown_pose!(Pose3d, Transform3d);
