//! Shared image declarations for screen-space and traced history pairs.
//! Their graph access and the retained textures use the same format and usage.

use crate::{
    binding,
    graph::{
        Access, AccessKind, FrameGraph, GraphError, ResourceDescriptor, ResourceId, ResourceScope,
        TextureKind,
    },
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

/// One history type describes both submitted images in the graph and on the device.
#[derive(Clone, Copy)]
pub(super) struct HistoryImage {
    owner: u64,
    format: wgpu::TextureFormat,
}

impl HistoryImage {
    pub(super) const fn new(owner: u64, format: wgpu::TextureFormat) -> Self {
        Self { owner, format }
    }

    pub(super) fn declare(
        self,
        graph: &mut FrameGraph,
        epoch: u64,
        extent: [u32; 2],
    ) -> Result<[ResourceId; 2], GraphError> {
        let mut side = || {
            graph.resource(
                descriptor(extent, self.format),
                ResourceScope::History {
                    owner: self.owner,
                    epoch,
                    initialized: true,
                },
            )
        };
        Ok([side()?, side()?])
    }

    pub(super) fn write(self, slot: u32) -> wgpu::BindGroupLayoutEntry {
        write(slot, self.format)
    }

    pub(super) fn bytes_per_pixel(self) -> u64 {
        // Two uncompressed colour planes, one for each submitted side.
        2 * u64::from(self.format.block_copy_size(None).expect("colour history"))
    }

    pub(super) fn views(
        self,
        device: &wgpu::Device,
        label: &str,
        [width, height]: [u32; 2],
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
                    format: self.format,
                    usage: USES | PROBE_COPY,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        })
    }
}

pub(super) fn frame_parameters(graph: &mut FrameGraph, bytes: u64) -> Result<Access, GraphError> {
    let uniform = graph.resource(
        ResourceDescriptor::Buffer {
            bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        },
        ResourceScope::Imported { initialized: true },
    )?;
    Ok(Access::new(uniform, 0..bytes, AccessKind::UniformRead))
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
