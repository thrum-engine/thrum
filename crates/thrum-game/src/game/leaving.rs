//! What a scene had yet to tell when the world left it.
//!
//! A picture tells what a tick did once it shows the tick's end, and the picture after a scene change is
//! the new scene's. So the frame functions of the scene that was left read what they were on the way to,
//! as in a last picture of it that nobody sees: its sounds are heard and what it keeps on this screen is
//! kept, and what it drew goes with it.
use super::{TestGame, screen::finish_sound};
use crate::{
    Frame,
    frame::{FrameCallback, Picture, events::at_the_end, menu::Offered},
    runtime::Transition,
};

impl TestGame {
    /// Read the last events of a scene that this commit left, before the new one's are kept.
    pub(super) fn tell_the_scene_that_was_left(
        &mut self,
        departing: Option<std::sync::Arc<thrum_core::sim::PublicationPage>>,
    ) {
        if !matches!(
            self.session.world.candidate.transition,
            Some(Transition::Scene(..))
        ) {
            return;
        }
        let stepped = self.session.world.history.latest_tick() == self.session.world.runtime.tick()
            && self
                .session
                .world
                .history
                .committed_state()
                .stage
                .scene_entry
                == self.session.world.authority.state.stage.scene_entry;
        let left = if stepped {
            self.session.world.history.previous_state()
        } else {
            // A change between ticks, which the history does not have yet.
            Some(self.session.world.history.committed_state())
        };
        let tick = self
            .session
            .world
            .runtime
            .tick()
            .checked_sub(u64::from(stepped));
        let (Some(state), Some(tick), Some(events)) =
            (left, tick, &self.presentation.frames_events)
        else {
            return;
        };
        // A scene that no picture showed tells nobody anything.
        if self.presentation.shown_scene != Some(state.stage.scene_entry) {
            return;
        }
        let through = at_the_end(tick);
        #[cfg(feature = "multiplayer")]
        let ahead = {
            let told = &mut self.presentation.screen.predicted_events;
            told.reach(through) || told.has_certain()
        };
        #[cfg(not(feature = "multiplayer"))]
        let ahead = false;
        let callbacks = &self.definition.frames[state.stage.scene];
        let waiting: Vec<_> = callbacks
            .iter()
            .filter(|callback| {
                callback.reads_events && ahead
                    || callback.waits_for(&self.presentation.screen, events, through)
            })
            .collect();
        if waiting.is_empty() {
            return;
        }
        let page = [
            departing,
            self.session.world.runtime.latest(),
            self.session.world.runtime.previous(),
        ]
        .into_iter()
        .flatten()
        .find(|page| page.id().tick == tick);
        let Some(page) = page else {
            return;
        };
        let Some(published) = std::iter::once(&self.presentation.published.current)
            .chain(&self.presentation.published.previous)
            .find(|held| std::sync::Arc::ptr_eq(&held.page, &page))
        else {
            return;
        };
        let state = &published.context;
        let index = thrum_core::sim::PublicationIndex::new(std::sync::Arc::clone(&page));
        let rate = self.definition.program.rate();
        let tick = state.shown_tick(tick, rate);
        let alpha = state.way_through(1.0);
        let picture = Picture {
            world: state,
            confirmed: None,
            names: self.definition.program.names(),
            events,
            reached: through,
            frame: Frame::sample(tick, alpha, false, self.presentation.screen.seconds, 0.0),
            index: &index,
            page: &page,
            alpha,
            saves: (
                &self.presentation.saves,
                &self.definition.program.content,
                &self.definition.program.prefabs,
            ),
            offered: Offered {
                local: &self.presentation.local_settings,
                shared: &self.definition.shared_settings,
                world_is_theirs: false,
            },
        };
        let screen = &mut self.presentation.screen;
        // Where the game goes from here, and whether it waits, is no longer this scene's to ask.
        let pause = screen.submission.requested_pause.take();
        let scene = screen.submission.requested_scene.get_mut().take();
        // What the player pressed since is for the new scene's first picture.
        let pressed = screen.input.put_presses_by();
        let interface = screen.interface.get_mut();
        interface.activation = None;
        interface.edits.clear();
        let has_menu = callbacks.iter().any(FrameCallback::is_menu);
        let told = screen.call(waiting.into_iter(), has_menu, picture);
        screen.input.give_presses_back(pressed);
        screen.submission.requested_pause.set(pause);
        screen.submission.requested_scene.replace(scene);
        if let Err(fault) = told {
            screen.diagnostics.push(fault.to_string());
        }
        finish_sound(
            screen,
            state,
            &index,
            &page,
            Some(events),
            [alpha, 0.0],
            self.session.hosted,
        );
    }
}
