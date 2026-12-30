//! A texture before staging and the portable colour seen by rays.

use std::collections::HashMap;
use std::sync::Arc;
use thrum_asset::{
    AssetError, ContentHash, FontProduct, Ktx2, Ktx2Format, Products as Source, Profile,
    SheetProduct,
};

pub(super) enum OpenedTexture {
    Image(Ktx2),
    Sheet(Arc<SheetProduct>),
    Font(Arc<FontProduct>, Arc<SheetProduct>),
}

impl OpenedTexture {
    pub(super) fn texture(&self) -> &Ktx2 {
        match self {
            Self::Image(texture) => texture,
            Self::Sheet(sheet) | Self::Font(_, sheet) => sheet.texture(),
        }
    }
}

pub(super) fn mean_linear_rgb_from_ktx(ktx: &Ktx2) -> Option<[f32; 3]> {
    let srgb = match ktx.format() {
        Ktx2Format::Rgba8Srgb => true,
        Ktx2Format::Rgba8Unorm => false,
        _ => return None,
    };
    let level = ktx.levels().last()?;
    let data = ktx.level_data(level);
    let pixels = data.as_chunks::<4>().0;
    if pixels.is_empty() {
        return None;
    }
    let mut sum = [0.0f64; 3];
    for pixel in pixels {
        for channel in 0..3 {
            let v = f64::from(pixel[channel]) / 255.0;
            sum[channel] += if srgb { srgb_to_linear(v) } else { v };
        }
    }
    let count = pixels.len() as f64;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "mean linear RGB channels lie in [0, 1] and fit f32"
    )]
    Some([
        (sum[0] / count) as f32,
        (sum[1] / count) as f32,
        (sum[2] / count) as f32,
    ])
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A mean belongs to the actual RGBA product. Two names can sample one
/// compressed texture but resolve to different portable pixels, and a
/// previous scene may have uploaded that image without needing any rays.
#[derive(Clone, Default)]
pub(super) struct HitColours(Arc<HashMap<ContentHash, [f32; 3]>>);

impl HitColours {
    pub(super) fn colour(&self, hash: &ContentHash) -> Option<[f32; 3]> {
        self.0.get(hash).copied()
    }

    pub(super) fn include(&mut self, previous: &Self) {
        Arc::make_mut(&mut self.0).extend(previous.0.as_ref());
    }

    fn known(&mut self, previous: &Self, hash: ContentHash) -> Option<[f32; 3]> {
        if let Some(colour) = self.colour(&hash) {
            return Some(colour);
        }
        let colour = previous.colour(&hash)?;
        Arc::make_mut(&mut self.0).insert(hash, colour);
        Some(colour)
    }

    pub(super) fn named(
        &mut self,
        previous: &Self,
        source: Source<'_>,
        name: &str,
        sampled: ContentHash,
        opened: Option<&OpenedTexture>,
    ) -> Result<Option<[f32; 3]>, AssetError> {
        if let Some(colour) = self.known(previous, sampled) {
            return Ok(Some(colour));
        }
        if let Some(colour) = opened.and_then(|image| mean_linear_rgb_from_ktx(image.texture())) {
            Arc::make_mut(&mut self.0).insert(sampled, colour);
            return Ok(Some(colour));
        }
        let Some(portable) = source.resolve(name, &[Profile::Portable]) else {
            return Ok(None);
        };
        let hash = portable.product;
        if let Some(colour) = self.known(previous, hash) {
            return Ok(Some(colour));
        }
        let colour = Ktx2::open(source.map(&hash)?)
            .ok()
            .and_then(|image| mean_linear_rgb_from_ktx(&image));
        if let Some(colour) = colour {
            Arc::make_mut(&mut self.0).insert(hash, colour);
        }
        Ok(colour)
    }
}
