//! Immutable tile meanings for level construction and drawing.
//! A spawn refers to a slot in the scene program. Keeping a layout
//! alive never keeps a callback or its captured values alive.

use std::collections::BTreeMap;

use super::tilemap::Mark;
use crate::{Error, Num, Result, SolidLayer};

/// The gameplay part of one glyph in a multiplayer declaration.
/// Callback slots have the same ordering as the authored sheet.
#[cfg(feature = "multiplayer")]
pub(crate) struct Declaration {
    pub(crate) code: char,
    pub(crate) solid: Option<(SolidLayer, bool)>,
    pub(crate) mark: Option<Mark>,
    pub(crate) slot: Option<usize>,
}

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

    pub(crate) fn new(sheet: String) -> Self {
        Self {
            sheet,
            ..Self::default()
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    pub(crate) fn set_size(&mut self, size: Num) {
        self.size = size;
    }

    pub(crate) fn set_solid(&mut self, glyph: char, layer: SolidLayer, one_way: bool) {
        self.glyphs.entry(glyph).or_default().solid = Some((layer, one_way));
    }

    pub(crate) fn set_mark(&mut self, glyph: char, mark: Mark) {
        self.glyphs.entry(glyph).or_default().mark = Some(mark);
    }

    pub(crate) fn set_tile(&mut self, glyph: char, tile: String) {
        self.glyphs.entry(glyph).or_default().tile = Some(tile);
    }

    pub(crate) fn names(&self, glyph: char) -> bool {
        self.glyphs.contains_key(&glyph)
    }

    /// Replacing a glyph keeps its slot. Iteration follows glyph order.
    pub(crate) fn assign(&mut self, glyph: char, next: usize) -> usize {
        *self
            .glyphs
            .entry(glyph)
            .or_default()
            .spawn
            .get_or_insert(next)
    }

    pub(crate) fn spawn(&self, glyph: char) -> Option<usize> {
        self.glyphs.get(&glyph)?.spawn
    }

    pub(crate) fn spawns(&self) -> impl Iterator<Item = usize> + '_ {
        self.glyphs.values().filter_map(|glyph| glyph.spawn)
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn tile_size(&self) -> Num {
        self.size
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn declarations(&self) -> impl ExactSizeIterator<Item = Declaration> + '_ {
        self.glyphs.iter().map(|(&code, glyph)| Declaration {
            code,
            solid: glyph.solid,
            mark: glyph.mark,
            slot: glyph.spawn,
        })
    }

    pub(crate) fn validate(&self) -> Result {
        if self.size <= 0 || !thrum_core::profile::StateEncode::is_finite(&self.size.0) {
            return Err(Error::invalid(
                "tile size",
                "use a finite positive tile size",
            ));
        }
        if self.glyphs.contains_key(&' ') {
            return Err(Error::invalid("tileset", "a space must stay empty"));
        }
        Ok(())
    }
}
