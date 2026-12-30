//! Caster bounds and raster state shared by all the cooked shadow passes.

use crate::records::INSTANCE_BYTES;
use thrum_render::contribution::{SceneShadowSurface, ShadowBounds};

pub(super) fn world_caster_bounds(
    model: glam::Mat4,
    min: glam::Vec3,
    max: glam::Vec3,
) -> Option<ShadowBounds> {
    let (low, high) = world_box(model, min, max)?;
    ShadowBounds::new(low.to_array(), high.to_array())
}

/// World-space axis-aligned box of a placed local box, or `None` if a corner is not finite.
pub(crate) fn world_box(
    model: glam::Mat4,
    min: glam::Vec3,
    max: glam::Vec3,
) -> Option<(glam::Vec3, glam::Vec3)> {
    let mut low = glam::Vec3::splat(f32::INFINITY);
    let mut high = glam::Vec3::splat(f32::NEG_INFINITY);
    for corner in 0..8 {
        let local = glam::Vec3::new(
            if corner & 1 == 0 { min.x } else { max.x },
            if corner & 2 == 0 { min.y } else { max.y },
            if corner & 4 == 0 { min.z } else { max.z },
        );
        let world = model.transform_point3(local);
        if !world.is_finite() {
            return None;
        }
        low = low.min(world);
        high = high.max(world);
    }
    Some((low, high))
}

pub(super) fn shadow_pipeline(
    device: &thrum_render::runtime::PipelineDevice,
    surface: &SceneShadowSurface<'_>,
) -> thrum_render::runtime::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("cooked Sun casters"),
        bind_group_layouts: &[Some(surface.view_layout)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cooked Sun casters"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../shadow.wgsl").into()),
    });
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some("cooked Sun casters"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: INSTANCE_BYTES,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4],
                }),
            ],
        },
        primitive: caster_primitive(surface),
        depth_stencil: Some(caster_depth(surface)),
        multisample: wgpu::MultisampleState::default(),
        fragment: None,
        multiview_mask: None,
        cache: None,
    })
}

pub(crate) fn caster_primitive(surface: &SceneShadowSurface<'_>) -> wgpu::PrimitiveState {
    // At low Sun the terrain's Sun-facing faces are grazing slivers. The
    // faces aimed away from the Sun must also rasterize to close the caster.
    wgpu::PrimitiveState {
        cull_mode: None,
        unclipped_depth: surface.unclipped_depth,
        ..Default::default()
    }
}

pub(crate) fn caster_depth(surface: &SceneShadowSurface<'_>) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: surface.depth_format,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Greater),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}
