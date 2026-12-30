//! Pass labels, attachment allocation and composition shared by the lattice and the front.
use thrum_render::contribution::{
    AfterOpaqueKind, AfterOpaquePass, EffectAccess, EffectCadence, SceneSurface,
};

pub(crate) const TRACE: &str = "cloud trace";
pub(super) const COMPOSE: &str = "cloud compose";
pub(crate) const FIELD: &str = "cloud internal field";
pub(super) const TRACE_TEXTURE_OWNER: u64 = 100;
pub(super) const HISTORY_TEXTURE_OWNER: u64 = 103;

pub(super) fn declaration(
    name: &str,
    kind: AfterOpaqueKind,
    accesses: Vec<EffectAccess>,
) -> AfterOpaquePass {
    AfterOpaquePass {
        name: name.into(),
        kind,
        cadence: EffectCadence::EveryFrame,
        accesses,
        depth: kind != AfterOpaqueKind::PreTone,
        write_depth: false,
        refraction: false,
        images: thrum_render::contribution::AfterOpaqueImages::None,
    }
}

pub(super) fn stop_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

pub(super) fn transport_textures(
    device: &wgpu::Device,
    extent: [u32; 2],
    ground: bool,
) -> [wgpu::Texture; 2] {
    std::array::from_fn(|_| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cloud layer transport"),
            size: wgpu::Extent3d {
                width: extent[0].div_ceil(2),
                height: extent[1].div_ceil(2),
                depth_or_array_layers: if ground { 4 } else { 1 },
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    })
}

/// The carrier of a sky ray can differ. The colour, motion and reactive
/// attachments all have the same blend contract at this boundary.
pub(super) fn compose_pipeline(
    surface: &SceneSurface<'_>,
    input: &wgpu::BindGroupLayout,
    compose_layout: &wgpu::BindGroupLayout,
    compose_shader: &wgpu::ShaderModule,
    write_motion: bool,
) -> thrum_render::runtime::RenderPipeline {
    let device = surface.device;
    let compose_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(COMPOSE),
        bind_group_layouts: &[Some(surface.view_layout), Some(input), Some(compose_layout)],
        immediate_size: 0,
    });
    let mut targets = surface.color_formats.map(|format| {
        Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::SrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })
    });
    if let Some(motion) = &mut targets[1] {
        if !write_motion {
            motion.write_mask = wgpu::ColorWrites::empty();
        }
        motion.blend = Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        });
    }
    if let Some(reactive) = &mut targets[2] {
        reactive.blend = Some(wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        });
    }
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(COMPOSE),
        layout: Some(&compose_pipeline_layout),
        vertex: wgpu::VertexState {
            module: compose_shader,
            entry_point: Some("vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: compose_shader,
            entry_point: Some("fragment"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}
