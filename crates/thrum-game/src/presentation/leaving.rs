//! What a scene had yet to tell when the world left it.
//!
//! A picture tells what a tick did once it shows the tick's end, and the picture after a scene change is
//! the new scene's. So the frame functions of the scene that was left read what they were on the way to,
//! as in a last picture of it that nobody sees: its sounds are heard and what it keeps on this screen is
//! kept, and what it drew goes with it.
use super::Presentation;
use crate::game::screen::recipe::FrameRecipe;
use crate::presentation::driver::finish_sound;
use crate::run::events::at_the_end;
use crate::{
    Frame,
    frame::{FrameCallback, Picture, menu::offer::Offered},
};

impl Presentation {
    /// Finish the outgoing picture before changing the screen's one identity table.
    pub(crate) fn finish_scene(&mut self, definition: FrameRecipe<'_>, hosted: bool) {
        self.finish_scene_to(definition, hosted, None);
    }

    pub(crate) fn finish_scene_to(
        &mut self,
        definition: FrameRecipe<'_>,
        hosted: bool,
        warnings: Option<&mut Vec<String>>,
    ) {
        let (inputs, screens) = self.frame_inputs();
        let Some(events) = inputs.events() else {
            return;
        };
        let published = inputs.published().current();
        let page = &published.page;
        let state = &published.context;
        let mut sounded = false;
        for screen in screens {
            if screen.shown_scene != Some(state.stage.scene_entry) {
                continue;
            }
            let tick = page.id().tick;
            let through = at_the_end(tick);
            #[cfg(feature = "multiplayer")]
            let ahead = {
                let told = &mut screen.predicted_events;
                told.reach(through) || told.has_certain()
            };
            #[cfg(not(feature = "multiplayer"))]
            let ahead = false;
            let callbacks = &definition.frames()[state.stage.scene];
            let waiting: Vec<_> = callbacks
                .iter()
                .filter(|callback| {
                    callback.reads_events && ahead || callback.waits_for(screen, events, through)
                })
                .collect();
            if waiting.is_empty() {
                continue;
            }
            let index = inputs.published().slots();
            let rate = definition.program().rate();
            let tick = state.shown_tick(tick, rate);
            let alpha = state.way_through(1.0);
            let picture = Picture {
                world: state,
                tool_hold: inputs.tool_hold,
                confirmed: None,
                names: definition.program().names(),
                command_readers: &definition.program().command_readers,
                events,
                reached: through,
                frame: Frame::sample(tick, alpha, false, screen.seconds, 0.0),
                index,
                page,
                alpha,
                saves: (
                    inputs.saves(),
                    &definition.program().content,
                    &definition.program().prefabs,
                ),
                offered: Offered {
                    local: inputs.local_settings(),
                    shared: definition.shared_settings(),
                    world_is_theirs: false,
                },
            };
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
            sounded = true;
        }
        if sounded {
            let alpha = state.way_through(1.0);
            finish_sound(self, [alpha, 0.0], hosted, warnings);
        }
    }
}
