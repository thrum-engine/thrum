//! Effect graph declarations shared by the weather volume, storm and ground mist.
use thrum_render::{
    contribution::{EffectAccess, EffectCadence, EffectPass},
    graph::{AccessKind as A, ResourceDescriptor as D},
};

pub(crate) fn access(resource: usize, kind: A, end: u64) -> EffectAccess {
    EffectAccess {
        resource,
        kind,
        range: 0..end,
        view: None,
        history: None,
    }
}

pub(crate) fn compute(name: &str, accesses: Vec<EffectAccess>) -> EffectPass {
    EffectPass {
        name: name.into(),
        cadence: EffectCadence::EveryFrame,
        async_eligible: true,
        accesses,
    }
}

// A volume has one layer. Its depth may exceed the array-layer limit.
pub(crate) fn volume_texture(texture: &wgpu::Texture) -> D {
    D::Texture {
        dimension: thrum_render::graph::TextureKind::D3 {
            depth: texture.depth_or_array_layers(),
        },
        width: texture.width(),
        height: texture.height(),
        layers: 1,
        mips: 1,
        samples: 1,
        format: texture.format(),
        usage: texture.usage(),
    }
}
