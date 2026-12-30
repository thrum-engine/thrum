pub(crate) mod births;
mod controller;
pub(in crate::game::multiplayer) use controller::ControllerRules;
mod emissions;
mod snapshot;
pub(crate) mod told;
pub(crate) mod whole;
pub(crate) use emissions::{Happened, ScreenEmissions};
use snapshot::EventHistory;
pub(crate) use snapshot::Snapshot;
pub(crate) mod presentation;
pub(crate) use presentation::Presentation;

use std::sync::Arc;

use thrum_network::session::{Client, ControllerInput, ControllerView, PredictedController, World};

use super::world::MatchWorld;
use crate::{
    Data, Entity, PlayerStatus,
    definition::column::controller::Columns,
    input::frame::session::{Sample, Wire, admitted},
};

/// Bind each selected column once at the controller boundary. Both the
/// interpolated pose and the character run sample these same endpoints.
#[expect(
    clippy::cast_possible_truncation,
    reason = "playout fraction is within 0..=1"
)]
pub(super) fn project(view: &ControllerView<Snapshot>) -> presentation::Character<'_> {
    fn motion<T: Data>(view: &ControllerView<Snapshot>) -> Option<presentation::Motion<'_, T>> {
        Some(presentation::Motion {
            to: view.current.columns.get()?,
            from: view.previous.columns.get(),
        })
    }

    let entity = view.current.entity;
    let scene_entry = view.current.state.stage.scene_entry;
    presentation::Character {
        entity,
        scene_entry,
        tick: view.tick,
        predicted: view.predicted,
        alpha: view.interpolation as f32,
        cut: view.previous.entity != entity
            || view.previous.state.stage.scene_entry != scene_entry
            || view.current.state.hierarchy.cuts.contains(entity),
        two: motion(view),
        three: motion(view),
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
        let columns = Columns::read(&reads.columns, bindings, &view, handle);
        let state = confirmed.for_controller(occupant.player, entity);
        let resources = confirmed.resources.project(&reads.resources);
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
