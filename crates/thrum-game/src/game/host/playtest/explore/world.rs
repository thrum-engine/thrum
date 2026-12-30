//! A world kept whole in memory, and put back in any game of the same rules.

use thrum_core::sim::RuntimeCapture;

use {
    crate::runtime::AuthorityState,
    crate::{Result, TestGame},
};

/// Everything the rules can read at one tick. It holds nothing of the game that made it, so a game
/// of the same rules on another thread can play on from it.
pub(super) struct World {
    capture: RuntimeCapture,
    state: AuthorityState,
}

impl World {
    pub(super) fn tick(&self) -> u64 {
        self.capture.tick()
    }

    /// The memory its components take. What the resources hold is small beside it.
    pub(super) fn bytes(&self) -> usize {
        self.capture.reserved_bytes()
    }
}

impl TestGame {
    pub(super) fn keep_world(&self) -> World {
        World {
            capture: self.session.world().runtime().capture(),
            state: self.session.world().state().clone(),
        }
    }

    /// Go on from a world that was kept, as if play had led there. This is
    /// [`rewind`](Self::rewind) to a tick that need not be of this game's own past, and lets go of
    /// the same things.
    pub(super) fn put_back(&mut self, world: &World) -> Result {
        self.session
            .world_mut()
            .restore_twin(&world.capture, &world.state)?;
        self.session.discard_branch_inputs();
        let (live, storage) = self.session.checkpoint();
        storage.rewind(live.state(), world.tick())?;
        self.session.saves_mut().cancel();
        self.session.record_mut().recording = None;
        self.session.record_mut().recorded_file = None;
        self.screens.active_mut().rewind_viewers();
        self.session.inbox().clear();
        self.screens
            .active_mut()
            .reset_events(world.tick(), self.definition.frames());
        // The next scene may have the number of the last, and its screen starts anew.
        self.session.controls_mut().input_scene = None;
        self.hold_on();
        self.settle_seats();
        self.sync_input_state();
        Ok(())
    }

    /// Hold what the last tick was given, as a test that goes on from it would. Every attempt begins
    /// so, and so does its part of a play that goes the whole way again.
    pub(super) fn hold_on(&mut self) {
        self.session.resume_controls();
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    #[derive(Resource, Default)]
    struct Moves(u32);

    #[test]
    fn putting_back_a_paused_world_discards_a_staged_single_step() -> Result {
        let mut game = Game::new("Another attempt")
            .resource(Moves::default())
            .scene(|scene: &mut Scene| {
                scene.rules(|mut moves: ResMut<'_, Moves>| moves.0 += 1);
            })
            .test()?;
        game.step()?;
        let moved = game.resource::<Moves>()?.0;
        game.pause();
        game.step()?;
        let kept = game.keep_world();
        // Another attempt was going to run one tick through its pause.
        let staged = &mut game.session.controls_mut().inputs;
        let frames = staged.frames.as_ptr();
        staged.time_step = true;
        staged.cancel_restore = true;
        game.put_back(&kept)?;
        let current = &game.session.controls().inputs;
        assert_eq!(frames, current.frames.as_ptr());
        assert!(!current.cancel_restore);
        game.step()?;
        assert_eq!(game.resource::<Moves>()?.0, moved);
        game.unpause();
        game.step()?;
        assert_eq!(game.resource::<Moves>()?.0, moved + 1);
        Ok(())
    }
}
