//! Arrange viewers with the published scene and its frame recipe.
#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
pub(in crate::game) mod keys;
#[cfg(feature = "multiplayer")]
pub(in crate::game) mod lobby;
#[cfg(feature = "dev")]
pub(crate) mod mark;
pub(in crate::game) mod models;
pub(in crate::game) mod published;
pub(crate) mod recipe;
#[cfg(not(thrum_flat))]
#[cfg(any(
    test,
    all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    )
))]
pub(in crate::game) mod ribbon;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl crate::presentation::Presentation {
    pub(super) fn activity(&self) -> thrum_render::runtime::PresentationActivity {
        let viewers = self.viewers();
        let moving = viewers.iter().any(|screen| {
            let looks = screen.looks.borrow();
            screen.activity.redraw
                || screen.activity.camera_moved
                || screen
                    .activity
                    .time_read
                    .load(std::sync::atomic::Ordering::Relaxed)
                || screen.input.moving()
                || screen.interface.borrow().moving()
                || !looks.bursts.is_empty()
                || looks.particles.as_ref().is_some_and(|p| {
                    !p.settled.is_empty() || !p.settled3d.is_empty() || !p.pending_emits.is_empty()
                })
        });
        let travelling = crate::sound::AudioDirector::has_pending_travelling(
            viewers.iter().map(|s| s.speaker.borrow()),
        );
        thrum_render::runtime::PresentationActivity { moving, travelling }
    }
}

impl crate::presentation::Presentation {
    pub(super) fn count_for(&self, definition: recipe::FrameRecipe<'_>) -> usize {
        let scene = self.published().current().context.stage.scene;
        let view = &definition.views()[scene];
        self.screen_count(view.players && view.split.per_player)
    }

    pub(super) fn arrange(&mut self, definition: recipe::FrameRecipe<'_>) {
        let scene = self.published().current().context.stage.scene;
        let view = &definition.views()[scene];
        self.seat_viewers(
            view.players && view.split.per_player,
            view.context,
            |screen, events, tick| {
                #[cfg(not(thrum_flat))]
                screen.figures.know(
                    definition.assets,
                    definition.art().figures,
                    definition.art().cloths,
                );
                if let Some(events) = events {
                    let before = events.counts_through(tick.checked_sub(1));
                    for callback in &definition.frames()[scene] {
                        callback.enter_scene(screen, tick, &before);
                    }
                }
            },
        );
    }
}
