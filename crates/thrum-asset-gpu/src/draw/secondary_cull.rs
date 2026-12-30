//! One independent meshlet argument stream per prepared secondary view.

use thrum_render::binding;
use thrum_render::contribution::{SceneSurface, SecondaryView, SecondaryViewRecord};

use crate::load::resident::ResidentSet;
use crate::records::{CULL_BYTES, DRAW_ARGS_BYTES};

pub(super) struct SecondaryCull {
    pub(super) pipeline: thrum_render::runtime::ComputePipeline,
    pub(super) layout: wgpu::BindGroupLayout,
    pub(super) records: Vec<wgpu::Buffer>,
    limits: wgpu::Limits,
}

impl SecondaryCull {
    pub(super) fn new(surface: &SceneSurface<'_>, count: usize) -> Option<Self> {
        let record_bytes = size_of::<SecondaryViewRecord>() as u64;
        let limits = &surface.limits;
        // Unlike the ordinary cull, this layout needs two uniform bindings. Each
        // slot has its own buffers, so slot count never multiplies a binding size.
        if limits.max_uniform_buffers_per_shader_stage < 2
            || limits.max_uniform_buffer_binding_size < record_bytes.max(CULL_BYTES as u64)
            || limits.max_buffer_size < record_bytes
            || limits.max_bindings_per_bind_group <= 5
        {
            return None;
        }
        let device = surface.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cooked secondary cull"),
            entries: &[
                binding::uniform(0, wgpu::ShaderStages::COMPUTE, 0),
                binding::storage(1, wgpu::ShaderStages::COMPUTE, true, 0),
                binding::storage(2, wgpu::ShaderStages::COMPUTE, true, 0),
                binding::storage(3, wgpu::ShaderStages::COMPUTE, false, 0),
                binding::uniform(5, wgpu::ShaderStages::COMPUTE, 0),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cooked secondary cull"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let source = format!(
            "{}\n{}\n{}",
            SecondaryView::record_wgsl(),
            crate::records::CULL_SHADER,
            include_str!("secondary.wgsl"),
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cooked secondary cull"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.compute(&wgpu::ComputePipelineDescriptor {
            label: Some("cooked secondary cull"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("cull_secondary"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let records = (0..count)
            .map(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("cooked secondary cull view"),
                    size: record_bytes,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .collect();
        Some(Self {
            pipeline,
            layout: layout.into_raw(),
            records,
            limits: limits.clone(),
        })
    }

    /// Whether every placement a secondary view draws fits this cull. Coarse surface levels
    /// (`membership` above zero) draw in no secondary view.
    pub(super) fn admits(&self, set: &ResidentSet, membership: &[Option<usize>]) -> bool {
        let max_bytes = self
            .limits
            .max_buffer_size
            .min(self.limits.max_storage_buffer_binding_size);
        let auxiliary = |index: &usize| membership[*index].is_none_or(|level| level == 0);
        set.meshes
            .iter()
            .enumerate()
            .filter(|(index, _)| auxiliary(index))
            .all(|(_, placed)| {
                let mesh = &placed.mesh;
                mesh.ranges.is_some()
                    && u64::from(mesh.meshlet_count.max(1)) * DRAW_ARGS_BYTES <= max_bytes
                    && mesh.meshlet_count.div_ceil(64)
                        <= self.limits.max_compute_workgroups_per_dimension
            })
    }
}
