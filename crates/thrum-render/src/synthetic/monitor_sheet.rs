//! One optional group-two array. The scene pass reads only finished pictures.
//! A separate pass publishes both halves after all reads, including a camera
//! looking at its own screen. Queue order keeps that feedback one sample old.

use crate::monitor::{MONITOR_SIDE, MONITOR_SLOTS};
pub(super) const SHEET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(super) const LAYERS: u32 = 16;

pub(super) struct Sheet {
    pub(super) texture: wgpu::Texture,
}

impl Sheet {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        const {
            assert!(LAYERS as usize == MONITOR_SLOTS * 2);
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("in-world cameras"),
            size: wgpu::Extent3d {
                width: MONITOR_SIDE,
                height: MONITOR_SIDE,
                depth_or_array_layers: LAYERS,
            },
            format: SHEET_FORMAT,
            dimension: wgpu::TextureDimension::D2,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        Self { texture }
    }

    pub(super) fn view(&self) -> wgpu::TextureView {
        self.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    }

    pub(super) const fn entry() -> wgpu::BindGroupLayoutEntry {
        crate::binding::texture(
            7,
            wgpu::ShaderStages::FRAGMENT,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2Array,
        )
    }
}

pub(super) fn pipeline(module: &wgpu::ShaderModule) -> wgpu::RenderPipelineDescriptor<'_> {
    const OUTPUT: Option<wgpu::ColorTargetState> = Some(wgpu::ColorTargetState {
        format: SHEET_FORMAT,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    });
    const OUTPUTS: [Option<wgpu::ColorTargetState>; 2] = [OUTPUT, OUTPUT];
    wgpu::RenderPipelineDescriptor {
        label: Some("publish in-world camera"),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fragment"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &OUTPUTS,
        }),
        multiview_mask: None,
        cache: None,
    }
}
