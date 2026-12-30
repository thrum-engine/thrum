//! The same vertex and material layout for first preparation, reload and coverage.

use super::records::{STRIDE, Sample};
use thrum_render::binding;

pub(crate) const WIND: &str = include_str!("wind.wgsl");
pub(crate) const FORWARD: &str = include_str!("forward.wgsl");
/// The tier dissolve, for foliage passes that do not compose the scene's shader.
pub(super) const DISSOLVE: &str = thrum_render::contribution::PLANT_DISSOLVE_WGSL;
pub(crate) const ALPHA_CUTOFF: f64 = 0.5;
/// Forward foliage pipelines for main and secondary views, replaced atomically on material reload.
#[derive(Clone)]
pub(crate) struct ForwardPipelines {
    pub(crate) solid: Option<thrum_render::runtime::RenderPipeline>,
    pub(crate) cutout: Option<thrum_render::runtime::RenderPipeline>,
    pub(crate) secondary: Vec<[Option<thrum_render::runtime::RenderPipeline>; 2]>,
}

pub(super) fn mask_entry(slot: u32) -> wgpu::BindGroupLayoutEntry {
    binding::texture(
        slot,
        wgpu::ShaderStages::VERTEX,
        wgpu::TextureSampleType::Float { filterable: false },
        wgpu::TextureViewDimension::D2,
    )
}

pub(super) fn sample_entry(slot: u32, stages: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    binding::uniform(slot, stages, size_of::<Sample>() as u64)
}

// Only the coverage replay and the Sun cutout read the wind sample in
// the fragment stage. A lit plant spends its one fragment uniform on time.
pub(super) fn material_layout_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    layout_with_wind(wgpu::ShaderStages::VERTEX)
}

pub(super) fn layout_with_wind(wind: wgpu::ShaderStages) -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = Vec::from(binding::scene_material_entries());
    entries.extend([
        sample_entry(6, wind),
        mask_entry(7),
        binding::uniform(
            crate::material::surface::CLOCK_BINDING,
            wgpu::ShaderStages::FRAGMENT,
            crate::material::surface::CLOCK_BYTES,
        ),
    ]);
    entries
}

const POSITION: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];
const ATTRIBUTES: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![1 => Snorm16x2, 2 => Float32x2];
const INSTANCE: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
    3 => Float32x4,
    4 => Float32x4,
    5 => Float32x4,
    6 => Float32x4,
    7 => Float32,
    8 => Uint32,
    9 => Unorm16x4
];
pub(super) fn vertices() -> [Option<wgpu::VertexBufferLayout<'static>>; 3] {
    [
        Some(wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &POSITION,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &ATTRIBUTES,
        }),
        Some(wgpu::VertexBufferLayout {
            array_stride: STRIDE,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE,
        }),
    ]
}

/// A plant carries its colour in the varying material index. Read the
/// batch record first and apply that colour after any cooked hook.
pub(crate) fn material_reader(scene: &str, material: &str) -> String {
    format!(
        "{scene}\nfn fetch_material(input: VertexOutput) -> MaterialRecord {{ return plant_coloured({material}, input); }}"
    )
}

/// The one record of a cooked batch's material buffer.
pub(crate) const BATCH_MATERIAL: &str = "materials[0]";

/// The unhooked plant provider shares the cooked vertex and wind entries.
pub(crate) fn forward_source(scene: &str, cooked: &str) -> String {
    let source = material_reader(scene, BATCH_MATERIAL);
    format!("{source}\n{cooked}\n{WIND}\n{FORWARD}")
}

/// Build one forward foliage pipeline (solid or cutout, main or secondary). Both the unhooked
/// built-in path and hooked material reloads use this single descriptor.
#[expect(
    clippy::too_many_arguments,
    reason = "matches the render pipeline inputs shared by built-in and hooked foliage"
)]
pub(crate) fn forward_pipeline(
    device: &thrum_render::runtime::PipelineDevice,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    label: &'static str,
    fragment_entry: &'static str,
    alpha_cutoff: f64,
    color_formats: &[Option<wgpu::ColorTargetState>],
    depth: wgpu::DepthStencilState,
) -> thrum_render::runtime::RenderPipeline {
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("plant_vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &vertices(),
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(depth),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[
                    ("scene_two_sided_material", 1.0),
                    ("scene_alpha_cutoff", alpha_cutoff),
                    ("scene_plant_dissolve", 1.0),
                ],
                ..Default::default()
            },
            targets: color_formats,
        }),
        multiview_mask: None,
        cache: None,
    })
}
