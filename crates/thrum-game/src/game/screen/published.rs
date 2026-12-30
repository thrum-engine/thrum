//! The borrowed picture and its immutable recipe.
use super::recipe::FrameRecipe;
use crate::presentation::Presentation;
/// What an extractor may see. The index, page, hierarchy, resources and
/// animation clock all belong to one publication, even while the world runs.
#[derive(Clone, Copy)]
pub(in crate::game) struct PublishedView<'a> {
    pub(in crate::game) definition: FrameRecipe<'a>,
    pub(in crate::game) presentation: &'a Presentation,
}

impl<'a> PublishedView<'a> {
    pub(in crate::game) fn state(self) -> &'a crate::runtime::PublishedContext {
        &self.presentation.published().current().context
    }
}

#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl<'a> PublishedView<'a> {
    pub(in crate::game) fn page(self) -> &'a thrum_core::sim::PublicationPage {
        self.presentation.published().slots().page()
    }

    pub(in crate::game) fn tick(self) -> u64 {
        self.state()
            .pause
            .as_ref()
            .map_or_else(|| self.page().id().tick, |pause| pause.game_tick)
    }

    #[cfg(not(thrum_flat))]
    pub(in crate::game) fn viewers(self) -> &'a [crate::frame::ViewerScreen] {
        self.presentation.viewers()
    }
}

#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl<'a> PublishedView<'a> {
    pub(in crate::game) fn standing(self) -> crate::frame::standing::Standing<'a> {
        self.presentation
            .eye()
            .standing(self.state(), self.presentation.published().slots())
    }
}

impl<'a> PublishedView<'a> {
    pub(in crate::game) fn primary_standing(self) -> crate::frame::standing::Standing<'a> {
        self.presentation
            .primary()
            .standing(self.state(), self.presentation.published().slots())
    }
}
