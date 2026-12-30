//! Shared bindings for ground pages, soil making and grass.

use thrum_land::Page;
use thrum_render::runtime::{ComputePipeline, PipelineDevice};

pub(crate) const PAIR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Bytes a texel to paint takes: its soils, its normal and its height.
pub(crate) const TEXEL: u64 = 12;

pub(crate) const fn buffer(
    binding: u32,
    stages: wgpu::ShaderStages,
    uniform: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty: wgpu::BindingType::Buffer {
            ty: if uniform {
                wgpu::BufferBindingType::Uniform
            } else {
                wgpu::BufferBindingType::Storage { read_only: true }
            },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(crate) const fn texture(
    binding: u32,
    stages: wgpu::ShaderStages,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    }
}

pub(crate) const fn sampler(
    binding: u32,
    stages: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: stages,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

pub(crate) const fn written(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: PAIR,
            view_dimension: wgpu::TextureViewDimension::D2Array,
        },
        count: None,
    }
}

pub(crate) const PLAIN: wgpu::TextureSampleType =
    wgpu::TextureSampleType::Float { filterable: false };

/// Pages whose heights lie side by side in one layer, so that all of a land's fit the layers there are.
pub(crate) const ABREAST: u32 = 2;

/// Which group the ground's own entries are bound to, for the programs that share them, and where a
/// page's heights are.
pub(crate) fn group(at: u32) -> String {
    let side = Page::SIDE;
    format!(
        "const GROUND = {at}u;\nconst GROUND_ABREAST = {ABREAST}u;\nconst GROUND_SIDE = {side};\n"
    )
}

/// A program that computes.
pub(crate) fn compute(
    device: &PipelineDevice,
    label: &str,
    source: String,
    layouts: &[&wgpu::BindGroupLayout],
    entry: &str,
) -> ComputePipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layouts: Vec<_> = layouts.iter().copied().map(Some).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    device.compute(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        module: &module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

pub(crate) const fn bound(
    binding: u32,
    resource: wgpu::BindingResource<'_>,
) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}

/// Replace a buffer that is too small for so many bytes. It is true when the buffer is another one.
pub(crate) fn grow(device: &wgpu::Device, buffer: &mut wgpu::Buffer, bytes: u64) -> bool {
    if bytes <= buffer.size() {
        return false;
    }
    *buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ground"),
        size: bytes.next_power_of_two(),
        usage: buffer.usage(),
        mapped_at_creation: false,
    });
    true
}
