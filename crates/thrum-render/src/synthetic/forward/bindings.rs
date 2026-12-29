//! One view layout for the forward pass, its depth prepass, secondary views and picking.
//! The bucket route binds a segment with a dynamic offset. Other culled draws bind the whole list.

use crate::{
    binding,
    capabilities::culling::CullMode,
    synthetic::{
        air_shadow::{self, AirShadowPrepared},
        shadow,
        view::{AUX_BYTES, VIEW_BYTES},
    },
    visibility::VisibilityTarget,
};

/// One layout decision for primary, dry, and mirrored forward draws.
/// The full prepared cloud field stays available to the sky and exposure.
#[derive(Clone, Copy)]
pub(in crate::synthetic) struct Weather {
    pub(in crate::synthetic) cloud: crate::shaders::CloudVariant,
    pub(in crate::synthetic) charts: crate::atmosphere::overlay::ChartBindings,
    pub(in crate::synthetic) mapped: binding::StageBindings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::synthetic) enum CameraDraw {
    Forward,
    Depth,
    AmbientReceiver,
}

pub(in crate::synthetic) fn view_entries(
    meshes: bool,
    camera_mode: CullMode,
    shadow_stages: Option<wgpu::ShaderStages>,
    air_shadow: bool,
) -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX
                | wgpu::ShaderStages::FRAGMENT
                | wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(VIEW_BYTES as u64),
            },
            count: None,
        },
        binding::uniform(
            1,
            wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
            AUX_BYTES as u64,
        ),
    ];
    if meshes {
        entries.push(bucket_layout(VISIBLE_BINDING));
    } else {
        entries.extend(view_layout_entry(camera_mode));
    }
    if let Some(stages) = shadow_stages {
        entries.extend([
            binding::uniform(2, stages, shadow::SAMPLE_BYTES as u64),
            binding::texture(
                3,
                stages,
                wgpu::TextureSampleType::Depth,
                wgpu::TextureViewDimension::D2Array,
            ),
            binding::sampler(
                shadow::FILTER_SAMPLER_BINDING,
                stages,
                wgpu::SamplerBindingType::NonFiltering,
            ),
        ]);
        if air_shadow {
            entries.push(air_shadow::VIEW_ENTRY);
        }
    }
    entries
}

/// Forward view-group binding of the camera's visible slot list.
pub(in crate::synthetic) const VISIBLE_BINDING: u32 = 5;

/// The forward view-group entry the route binds per bucket.
fn bucket_layout(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: true,
            min_binding_size: wgpu::BufferSize::new(4),
        },
        count: None,
    }
}

/// Culled modes: the forward view-group entry for the compacted slot list.
fn view_layout_entry(mode: CullMode) -> Option<wgpu::BindGroupLayoutEntry> {
    (mode != CullMode::Direct)
        .then(|| binding::storage(VISIBLE_BINDING, wgpu::ShaderStages::VERTEX, true, 4))
}

pub(in crate::synthetic) fn visible_entry(
    target: Option<&VisibilityTarget>,
) -> Option<wgpu::BindGroupEntry<'_>> {
    target.map(|target| wgpu::BindGroupEntry {
        binding: VISIBLE_BINDING,
        resource: target.visible().as_entire_binding(),
    })
}

/// Forward vertex entry: Direct reads the physical slot with no list fetch.
pub(in crate::synthetic) fn vertex_entry(mode: CullMode) -> &'static str {
    match mode {
        CullMode::Direct => "vertex",
        CullMode::Frustum | CullMode::Occlusion => "compacted_vertex",
    }
}

/// A pick can borrow the live maps directly. An offscreen target has its own retained snapshot.
pub(in crate::synthetic) struct Sun<'a> {
    pub(in crate::synthetic) samples: &'a wgpu::Buffer,
    pub(in crate::synthetic) maps: &'a wgpu::TextureView,
    pub(in crate::synthetic) filter_sampler: &'a wgpu::Sampler,
}

impl<'a> From<&'a shadow::ShadowPrepared> for Sun<'a> {
    fn from(shadow: &'a shadow::ShadowPrepared) -> Self {
        Self {
            samples: &shadow.sample_buffer,
            maps: &shadow.maps().array_view,
            filter_sampler: &shadow.filter_sampler,
        }
    }
}

/// What the scene's view group holds, over a target's own `aux` record. `visible` is the list
/// of rows that a scene which culls or sorts its meshes draws from.
pub(in crate::synthetic) fn entries<'a>(
    view: &'a wgpu::Buffer,
    aux: &'a wgpu::Buffer,
    visible: Option<wgpu::BindGroupEntry<'a>>,
    sun: Option<Sun<'a>>,
    air: Option<&'a AirShadowPrepared>,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: view,
                offset: 0,
                size: wgpu::BufferSize::new(VIEW_BYTES as u64),
            }),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: aux.as_entire_binding(),
        },
    ];
    entries.extend(visible);
    if let Some(sun) = sun {
        entries.extend([
            wgpu::BindGroupEntry {
                binding: 2,
                resource: sun.samples.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(sun.maps),
            },
            wgpu::BindGroupEntry {
                binding: shadow::FILTER_SAMPLER_BINDING,
                resource: wgpu::BindingResource::Sampler(sun.filter_sampler),
            },
        ]);
    }
    entries.extend(air.map(AirShadowPrepared::view_entry));
    entries
}
