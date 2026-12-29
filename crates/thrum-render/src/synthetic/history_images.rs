//! Shared image declarations for screen-space and traced history pairs.
//! Their graph access and the retained textures use the same format and usage.

use crate::{
    binding,
    graph::{ResourceDescriptor, TextureKind},
};

const USES: wgpu::TextureUsages =
    wgpu::TextureUsages::TEXTURE_BINDING.union(wgpu::TextureUsages::STORAGE_BINDING);
const PROBE_COPY: wgpu::TextureUsages = if cfg!(feature = "creation-counters") {
    wgpu::TextureUsages::COPY_SRC.union(wgpu::TextureUsages::COPY_DST)
} else {
    wgpu::TextureUsages::empty()
};

pub(super) fn descriptor(
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> ResourceDescriptor {
    ResourceDescriptor::Texture {
        dimension: TextureKind::D2,
        width,
        height,
        layers: 1,
        mips: 1,
        samples: 1,
        format,
        usage: USES | PROBE_COPY,
    }
}

pub(super) fn history_views(
    device: &wgpu::Device,
    label: &str,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> [wgpu::TextureView; 2] {
    std::array::from_fn(|_| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: USES | PROBE_COPY,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    })
}

pub(super) fn sampled(
    slot: u32,
    stage: wgpu::ShaderStages,
    ty: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    binding::texture(slot, stage, ty, wgpu::TextureViewDimension::D2)
}

pub(super) fn write(slot: u32, format: wgpu::TextureFormat) -> wgpu::BindGroupLayoutEntry {
    binding::storage_texture(
        slot,
        wgpu::ShaderStages::COMPUTE,
        wgpu::StorageTextureAccess::WriteOnly,
        format,
        wgpu::TextureViewDimension::D2,
    )
}

pub(super) fn view_entry(slot: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding: slot,
        resource: wgpu::BindingResource::TextureView(view),
    }
}
