//! Sprite row and sheet values shared by the CPU packer and its WGSL reader.

pub(crate) use thrum_asset::layout::{SHEET_GUTTER, SHEET_MAX_MIP};
pub(crate) const PIXEL_FILTER_RADIUS: f32 = 1.25;
pub(crate) const SPRITE_DISC_KIND: u32 = 2;
pub(crate) const SPRITE_BOX_KIND: u32 = 3;
pub(crate) const SPRITE_PLATE_KIND: u32 = 4;
pub(crate) const SPRITE_GLYPH_KIND: u32 = 5;

/// Filtering for an embedded sprite sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum SpriteSampling {
    /// Coverage sampling preserves the authored grid at magnification.
    #[default]
    Pixel,
    /// Linear filtering between texels and mip levels.
    Smooth,
}
