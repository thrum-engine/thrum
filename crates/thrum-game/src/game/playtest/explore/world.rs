//! A world kept whole in memory, and put back in any game of the same rules.

use thrum_core::sim::RuntimeCapture;

use crate::{
    Error, Result,
    game::TestGame,
    runtime::{AuthorityState, Operation},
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
            capture: self.session.world.runtime.capture(),
            state: self.session.world.authority.state.clone(),
        }
    }

    /// Go on from a world that was kept, as if play had led there. This is
    /// [`rewind`](Self::rewind) to a tick that need not be of this game's own past, and lets go of
    /// the same things.
    pub(super) fn put_back(&mut self, world: &World) -> Result {
        let run = &mut *self.session.world;
        run.runtime
            .restore_published_twin(&world.capture)
            .map_err(|why| Error::invalid("kept world", why.to_string()))?;
        run.authority.state.clone_from(&world.state);
        run.authority.operation = Operation::Tick;
        run.runtime
            .publish_initial(&mut run.authority, &mut run.candidate);
        run.rebaseline();
        run.candidate
            .discard_levels_before(run.history.oldest_tick());
        self.session.pending_commands.clear();
        self.session
            .saves
            .storage
            .rewind(&self.session.world.authority.state, world.tick())?;
        self.session.saves.restore = None;
        self.session.record.recording = None;
        self.session.record.recorded_file = None;
        self.presentation
            .primary_mut()
            .submission
            .outbox
            .get_mut()
            .clear();
        self.presentation.primary_mut().reset_pose_cuts();
        self.presentation.primary_mut().drop_kicks();
        self.session.inbox.clear();
        if let Some(events) = self.presentation.events_mut() {
            *events = crate::frame::events::EventRing::default();
            let none = events.counts_through(None);
            for callback in self.definition.frames.iter().flatten() {
                callback.rewind(self.presentation.primary_mut(), world.tick(), &none, true);
            }
        }
        self.session.inputs.roster.clear();
        self.session.inputs.pause.clear();
        self.session.inputs.scene = None;
        self.session.inputs.settings.clear();
        *self
            .presentation
            .primary_mut()
            .submission
            .requested_scene
            .get_mut() = None;
        // The next scene may have the number of the last, and its screen starts anew.
        self.session.input_scene = None;
        self.hold_on();
        self.settle_seats();
        self.sync_input_state();
        Ok(())
    }

    /// Hold what the last tick was given, as a test that goes on from it would. Every attempt begins
    /// so, and so does its part of a play that goes the whole way again.
    pub(super) fn hold_on(&mut self) {
        self.session
            .sampler
            .resume(&self.session.world.authority.state.players.input);
    }
}
