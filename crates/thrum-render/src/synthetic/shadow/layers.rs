//! One mapping between Sun layers and their caster volumes for the graph,
//! the retained maps, and both primary and secondary contribution uploads.

use crate::features::shadow::SecondaryShadowCascade;
use crate::features::shadow::sun::SunLayerKey;
use crate::shader_constants::{SHADOW_HEIGHT_LAYER, SUN_OUTLINE_RADIUS, SUN_OUTLINE_SAMPLES};
use glam::Mat4;

/// Sun cascades, then the top-down caster height map.
pub(in crate::synthetic) const MAPS: usize = LAYERS as usize;
pub(in crate::synthetic) const HEIGHT_LAYER: usize = SHADOW_HEIGHT_LAYER as usize;
/// The same layer count for graph ranges and pipeline roles.
pub(in crate::synthetic) use crate::shader_constants::SHADOW_MAP_LAYERS as LAYERS;

pub(in crate::synthetic) const OUTLINE_EXTRA: u32 = SUN_OUTLINE_SAMPLES - 1;
pub(in crate::synthetic) const SECONDARY_CASCADES: u32 = 2;
pub(in crate::synthetic) const SECONDARY_LAYERS: u32 = SECONDARY_CASCADES * SUN_OUTLINE_SAMPLES;

pub(in crate::synthetic) fn layer_sample(index: usize, base: usize) -> (usize, usize) {
    if index < base {
        (index, 0)
    } else {
        let offset = index - base;
        (
            offset / OUTLINE_EXTRA as usize,
            offset % OUTLINE_EXTRA as usize + 1,
        )
    }
}

pub(in crate::synthetic) fn drawing_layers(count: u32, outlines: u32) -> impl Iterator<Item = u32> {
    (0..count)
        .chain(LAYERS..LAYERS + outlines * OUTLINE_EXTRA)
        .chain(std::iter::once(SHADOW_HEIGHT_LAYER))
}

pub(in crate::synthetic) fn cascade_radius(count: u32, reach: f32, index: usize) -> f32 {
    reach / (1u32 << (count as usize - index - 1)) as f32
}

pub(in crate::synthetic) fn outline_count(count: u32, reach: f32) -> u32 {
    u32::try_from(
        (0..count as usize)
            .take_while(|&index| cascade_radius(count, reach, index) <= SUN_OUTLINE_RADIUS)
            .count(),
    )
    .expect("outline count fits the cascade count")
}

pub(in crate::synthetic) fn layer_volume(
    slot: Option<usize>,
    index: usize,
    matrix: Mat4,
) -> SecondaryShadowCascade {
    let key = if slot.is_none() && index == HEIGHT_LAYER {
        SunLayerKey::Height
    } else {
        let base = if slot.is_some() {
            SECONDARY_CASCADES as usize
        } else {
            MAPS
        };
        let (cascade, sample) = layer_sample(index, base);
        SunLayerKey::Cascade {
            slot,
            cascade,
            sample,
        }
    };
    SecondaryShadowCascade::for_layer(matrix, key)
}
