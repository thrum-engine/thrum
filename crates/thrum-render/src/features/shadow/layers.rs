//! The active Sun passes for one upload, in their draw order.
use super::{bounds::ShadowBounds, sun::SunLayerKey};

/// Additional shifted drawings per cascade with a resolved Sun outline.
pub(crate) const OUTLINE_EXTRA: u32 = crate::shader_constants::SUN_OUTLINE_SAMPLES - 1;

/// Layers of the Sun's cascades, in graph and timing order. The height map
/// occupies its own slot between the base cascades and their outline samples.
pub(crate) fn cascade_layers(count: u32, outlines: u32) -> impl Iterator<Item = u32> + Clone {
    let first = crate::shader_constants::SHADOW_MAP_LAYERS;
    (0..count).chain(first..first + outlines * OUTLINE_EXTRA)
}

/// Orthographic footprint available before contributions choose caster depth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunLayer {
    /// Matches the draw callback's layer key.
    pub key: SunLayerKey,
    /// World metres covered by one viewport texel.
    pub metres_per_texel: f32,
    planes: [glam::Vec4; 4],
}

impl SunLayer {
    /// Tests only the four lateral planes, including touching bounds at any depth.
    #[must_use]
    pub fn overlaps(&self, bounds: ShadowBounds) -> bool {
        bounds.overlaps_planes(&self.planes, 16.0)
    }
}

/// Active draws in pass order, stored inline for the duration of upload.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunLayers<const N: usize> {
    layers: [SunLayer; N],
    len: usize,
}

impl<const N: usize> Default for SunLayers<N> {
    fn default() -> Self {
        Self {
            layers: [SunLayer {
                key: SunLayerKey::Height,
                metres_per_texel: 0.0,
                planes: [glam::Vec4::ZERO; 4],
            }; N],
            len: 0,
        }
    }
}

impl<const N: usize> SunLayers<N> {
    /// This recording's active layers. Idle and disabled maps have no entries.
    #[must_use]
    pub fn as_slice(&self) -> &[SunLayer] {
        &self.layers[..self.len]
    }

    pub(crate) fn push(&mut self, draw: &super::SecondaryShadowCascade, viewport: u32) {
        let [a, b, c, d, _, _] = draw.planes;
        self.layers[self.len] = SunLayer {
            key: draw.key,
            metres_per_texel: draw.lateral_width_m() / viewport as f32,
            planes: [a, b, c, d],
        };
        self.len += 1;
    }
}
