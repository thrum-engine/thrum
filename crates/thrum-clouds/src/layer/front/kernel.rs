//! Storm compute passes use the same group layout convention for density,
//! lighting, mist and shadows.
use thrum_render::runtime::PipelineDevice;
use wgpu::{BindGroupEntry as Entry, BindingResource as Resource};

pub(super) const FILL: &str = "cloud front density";
pub(super) const LIGHT: &str = "cloud front lighting";
pub(super) const SHADOW: &str = "cloud front shadow";
pub(super) const OVERLAY: &str = "cloud sky overlay";

pub(super) struct Kernel {
    pub(super) pipeline: thrum_render::runtime::ComputePipeline,
    pub(super) group: wgpu::BindGroup,
}

pub(super) fn buffer(
    device: &PipelineDevice,
    name: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(name),
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(super) fn tex(binding: u32, view: &wgpu::TextureView) -> Entry<'_> {
    Entry {
        binding,
        resource: Resource::TextureView(view),
    }
}

pub(super) fn buf(binding: u32, b: &wgpu::Buffer) -> Entry<'_> {
    Entry {
        binding,
        resource: b.as_entire_binding(),
    }
}

pub(super) fn sampler(binding: u32, s: &wgpu::Sampler) -> Entry<'_> {
    Entry {
        binding,
        resource: Resource::Sampler(s),
    }
}

pub(super) fn kernel(
    device: &PipelineDevice,
    label: &str,
    entry: &str,
    source: &str,
    groups: &[Option<&wgpu::BindGroupLayout>],
    entries: &[Entry<'_>],
) -> Kernel {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    compiled(device, label, entry, &module, groups, entries)
}

pub(super) fn compiled(
    device: &PipelineDevice,
    label: &str,
    entry: &str,
    module: &wgpu::ShaderModule,
    groups: &[Option<&wgpu::BindGroupLayout>],
    entries: &[Entry<'_>],
) -> Kernel {
    let layout = (!groups.is_empty()).then(|| {
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: groups,
            immediate_size: 0,
        })
    });
    let pipeline = device.compute(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: layout.as_deref(),
        module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &pipeline.get_bind_group_layout(if groups.is_empty() {
            0
        } else {
            u32::try_from(groups.len() - 1).expect("bounded layout")
        }),
        entries,
    });
    Kernel { pipeline, group }
}
