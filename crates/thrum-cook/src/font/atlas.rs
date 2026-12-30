//! Collect the glyph frames and metrics for the font and encode its sheets.

use image::{Rgba, RgbaImage};
use thrum_asset::Profile;
use thrum_asset::layout::{
    FONT_MAGIC, FontComposition, FontGlyph, FontKern, FontSize, NO_OUTLINE, font_tag,
};
use unicode_normalization::char::decompose_canonical;

use crate::texture::Quality;
use crate::write::ContainerWriter;
use crate::{CookError, sheet};

#[derive(Default)]
pub(super) struct Font {
    pub(super) sizes: Vec<FontSize>,
    pub(super) glyphs: Vec<FontGlyph>,
    pub(super) kerning: Vec<FontKern>,
    sheets: [Vec<(RgbaImage, [f32; 2])>; 3],
}

impl Font {
    pub(super) fn add_frames(
        &mut self,
        scale: u32,
        fill: (RgbaImage, [f32; 2]),
        outline: Option<(RgbaImage, [f32; 2])>,
        scalar: u32,
        advance: i32,
    ) -> Result<(), CookError> {
        let frames = &mut self.sheets[scale as usize - 1];
        let frame = index(frames.len())?;
        frames.push(fill);
        let outline = match outline {
            Some(outline) => {
                let index = index(frames.len())?;
                frames.push(outline);
                index
            }
            None => NO_OUTLINE,
        };
        self.glyphs.push(FontGlyph {
            scalar,
            frame,
            outline,
            advance,
        });
        Ok(())
    }

    pub(super) fn encode(self) -> Result<Vec<u8>, CookError> {
        let mut compositions: Vec<_> = self
            .glyphs
            .iter()
            .filter_map(|glyph| composition(glyph.scalar))
            .collect();
        compositions.sort_unstable_by_key(|entry| entry.pair);
        compositions.dedup_by_key(|entry| entry.pair);
        let mut writer = ContainerWriter::new(FONT_MAGIC)
            .section(font_tag::SIZES, &self.sizes)
            .section(font_tag::GLYPHS, &self.glyphs)
            .section(font_tag::KERNING, &self.kerning)
            .section(font_tag::COMPOSE, &compositions);
        for (tag, glyphs) in font_tag::SHEETS.into_iter().zip(self.sheets) {
            if !glyphs.is_empty() {
                let sheet =
                    sheet::pages::pack_font(glyphs)?.encode(Profile::Portable, Quality::Fast)?;
                writer = writer.section(tag, &sheet);
            }
        }
        Ok(writer.finish())
    }
}

fn composition(scalar: u32) -> Option<FontComposition> {
    let mut parts = [0; 2];
    let mut len = 0;
    decompose_canonical(char::from_u32(scalar)?, |part| {
        if let Some(slot) = parts.get_mut(len) {
            *slot = u32::from(part);
        }
        len += 1;
    });
    (len == 2).then_some(FontComposition {
        pair: parts,
        scalar,
    })
}

pub(super) fn missing_box(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let border = x == 0 || x + 1 == width || y == 0 || y + 1 == height;
        Rgba([255, 255, 255, if border { 255 } else { 0 }])
    })
}

pub(super) fn index(value: usize) -> Result<u32, CookError> {
    u32::try_from(value).map_err(|_| invalid("font table is too large"))
}

pub(super) fn invalid(reason: impl std::fmt::Display) -> CookError {
    CookError::Source(format!("font.json: {reason}"))
}
