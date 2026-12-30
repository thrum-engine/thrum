//! The game's interface as the paint list of one picture.

use super::Source;

impl Source {
    pub(super) fn paint(&mut self, extent: [u32; 2]) -> Option<thrum_ui::PaintList> {
        let interface = self.interface.as_ref()?;
        let mut game = self.game.borrow_mut();
        #[cfg(feature = "dev")]
        if game.frozen_trace() {
            // Only the replay's router saw these contacts. Repainting here
            // would erase focus and pressed feedback, including at T-1.
            return game.trace_paint().cloned();
        }
        let mut interface = interface.borrow_mut();
        if game.session.record().recording.is_some()
            && let Some(layout) = interface.recorded_layout()
        {
            game.observe_layout(layout);
        }
        let (viewport_pts, insets_pts) = interface.touch_metrics(extent);
        if game.screens.active().eye_index() == 0 {
            game.screens
                .active_mut()
                .primary_mut()
                .input
                .touch
                .set_viewport(viewport_pts, insets_pts);
            game.sync_touch_bindings();
        }
        let draft = game.screens.active().eye().interface.borrow();
        #[cfg(not(thrum_flat))]
        let cover = self.assets.loading.as_ref();
        #[cfg(not(thrum_flat))]
        let cover = cover.and_then(|loading| loading.borrow_mut().cover(game.definition.name()));
        #[cfg(not(thrum_flat))]
        let groups = cover
            .as_ref()
            .map_or(&draft.draft[..], std::slice::from_ref);
        #[cfg(thrum_flat)]
        let groups = &draft.draft[..];
        let modal = groups.iter().any(|group| group.place.exclusive());
        let touch = (!modal)
            .then(|| game.screens.active().eye().input.touch.overlay())
            .flatten();
        game.screens
            .active()
            .primary()
            .size_interface(&mut interface);
        let sheets = self.assets.interface_sheets();
        interface.renew(sheets);
        let groups = if interface.awaits_art(sheets, groups, game.screens.active().eye().observed) {
            &[]
        } else {
            groups
        };
        Some(interface.paint(extent, groups, touch.as_ref(), |_| {}))
    }
}
