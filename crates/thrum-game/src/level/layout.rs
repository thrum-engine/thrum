//! Immutable tile meanings for level construction and drawing.
//! A spawn refers to a slot in the scene program. Keeping a layout
//! alive never keeps a callback or its captured values alive.

use std::collections::BTreeMap;

use super::tilemap::Mark;
use crate::{Num, SolidLayer};

#[derive(Clone, Default)]
pub(super) struct Glyph {
    pub(super) solid: Option<(SolidLayer, bool)>,
    pub(super) mark: Option<Mark>,
    pub(super) spawn: Option<usize>,
    pub(super) tile: Option<String>,
}

#[derive(Clone)]
pub(crate) struct TileLayout {
    pub(super) sheet: String,
    pub(super) size: Num,
    pub(super) glyphs: BTreeMap<char, Glyph>,
}

impl Default for TileLayout {
    fn default() -> Self {
        Self {
            sheet: String::new(),
            size: Num::ONE,
            glyphs: BTreeMap::new(),
        }
    }
}

impl TileLayout {
    #[cfg(any(
        all(test, feature = "multiplayer"),
        all(
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )
    ))]
    pub(crate) fn drawn(&self, glyph: char) -> Option<&str> {
        self.glyphs.get(&glyph)?.tile.as_deref()
    }
}
