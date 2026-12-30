//! One sequence of map admissions in an attempted tick. An entity restore
//! replaces only the matching glyphs from maps already staged at that call.

use std::sync::atomic::{AtomicU64, Ordering};

use super::tilemap::Cell;
use crate::Vec2;

/// Where a glyph's spawn function was placed.
///
/// ```
/// use thrum::prelude::*;
/// fn coin(placed: Placed) -> impl Spawn { (Transform2d::at(placed.at.x, placed.at.y),) }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    /// The world position at the cell centre.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn x(placed: Placed) -> Num { placed.at.x }
    /// ```
    pub at: Vec2,
    /// The zero-based column and row.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn row(placed: Placed) -> u32 { placed.cell.1 }
    /// ```
    pub cell: Cell,
    /// The character in the level file.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn token(placed: Placed) -> char { placed.glyph }
    /// ```
    pub glyph: char,
}

/// Placement and restore both borrow the candidate. Their calls run in
/// authored order, so the counter has no other data to publish.
#[derive(Default)]
pub(crate) struct PlacementOrder(AtomicU64);

impl PlacementOrder {
    pub(crate) fn reset(&mut self) {
        *self.0.get_mut() = 0;
    }

    pub(super) fn take(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn current(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests;
