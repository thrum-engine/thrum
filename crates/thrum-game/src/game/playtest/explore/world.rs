//! A world kept whole in memory, and put back in any game of the same rules.

use thrum_core::sim::RuntimeCapture;

use crate::{Result, game::TestGame, runtime::AuthorityState};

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
        self.session.controls_mut().pending_commands.clear();
        let (live, storage) = self.session.checkpoint();
        storage.rewind(live.state(), world.tick())?;
        self.session.saves_mut().restore = None;
        self.session.record_mut().recording = None;
        self.session.record_mut().recorded_file = None;
        self.screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox
            .get_mut()
            .clear();
        self.screens.active_mut().primary_mut().reset_pose_cuts();
        self.screens.active_mut().primary_mut().drop_kicks();
        self.session.inbox().clear();
        if let Some(events) = self.screens.active_mut().events_mut() {
            *events = crate::frame::events::EventRing::default();
            let none = events.counts_through(None);
            for callback in self.definition.frames().iter().flatten() {
                callback.rewind(
                    self.screens.active_mut().primary_mut(),
                    world.tick(),
                    &none,
                    true,
                );
            }
        }
        self.session.controls_mut().inputs.roster.clear();
        self.session.controls_mut().inputs.pause.clear();
        self.session.controls_mut().inputs.scene = None;
        self.session.controls_mut().inputs.settings.clear();
        *self
            .screens
            .active_mut()
            .primary_mut()
            .submission
            .requested_scene
            .get_mut() = None;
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
