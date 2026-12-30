//! Attach the network replica to the current match. A sampled controller
//! endpoint borrows no host state once the projection has been made.
use super::world::MatchWorld;
use crate::game::multiplayer::prediction::Rules;
pub(super) use crate::game::multiplayer::prediction::{
    ControllerRules, Happened, Presentation, Snapshot, project, told, whole,
};
use crate::{
    Entity,
    input::frame::session::{Sample, Wire},
};
use thrum_network::session::{Client, ControllerInput, PredictedController, World};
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
impl PredictedController<MatchWorld> for Controller {
    type State = Snapshot;
    type Rules = Rules;

    fn read(world: &MatchWorld, slot: usize) -> Option<Snapshot> {
        Snapshot::capture(
            world.game.session.world(),
            world.tick(),
            slot,
            world.controller_rules.as_deref()?,
        )
    }

    fn step(
        snapshot: Snapshot,
        input: ControllerInput<'_, Sample>,
        rules: &Self::Rules,
    ) -> Snapshot {
        Snapshot::step(snapshot, &input, rules)
    }
    fn same_bits(first: &Snapshot, second: &Snapshot) -> bool {
        Snapshot::same_bits(first, second)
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
