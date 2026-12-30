//! Dimensions and conversions used when sampling a terrain grid.

use thrum_core::profile::Number;

/// Cells along a side of a [`crate::Tile`] and of a [`crate::Page`].
pub const TILE_CELLS: i32 = 64;
/// Heights along a side of a [`crate::Tile`], both edges included.
pub const TILE_SIDE: i32 = TILE_CELLS + 1;

pub(crate) fn n(value: i32) -> Number {
    Number::from_i32(value)
}

/// A grid index that is known not to be negative.
pub(crate) fn index(value: i32) -> usize {
    usize::try_from(value).unwrap_or(0)
}
