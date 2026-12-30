//! Prepare the SDR and extended-range pipelines and their paired exposure bindings together.

use super::{
    edr,
    inputs::{PreToneViews, picture_layout},
    lens::LENS_BYTES,
};
use crate::{
    binding,
    render_config::OUTPUT_FORMAT,
    synthetic::{camera_bloom::Glow, exposure},
};

/// Whether the Mac backing-grid diagnostic is requesting exact 8-bit output.
#[cfg(target_os = "macos")]
pub fn mac_backing_grid_requested() -> bool {
    std::env::var("THRUM_MAC_PATTERN").as_deref() == Ok("1")
}

/// One way to turn the scene into a display's colours, for 8 bits and for an extended range.
#[derive(Clone)]
pub(super) struct Tone {
    pipeline: crate::device::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    edr: Option<edr::EdrTone>,
}

/// The bindings of one [`Tone`] for each exposure side, with their recorded draws.
pub(super) struct ToneInput {
    groups: [wgpu::BindGroup; 2],
    sdr_draws: Option<[wgpu::RenderBundle; 2]>,
    edr_draws: Option<[wgpu::RenderBundle; 2]>,
}

/// The text of a display and what stands between the scene and the picture in it.
pub(super) enum Text {
    Plain,
    Lens(String),
    Made(String),
}

impl Tone {
    /// The bindings of a lens follow the plain ones, those of the glow follow them, and those of a game's
    /// own hand come last.
    pub(super) fn new(device: &crate::device::PipelineDevice, text: &Text, glow: bool) -> Self {
        let filtered = !matches!(text, Text::Plain);
        let mut entries = vec![
            binding::texture(
                0,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Float {
                    filterable: filtered,
                },
                wgpu::TextureViewDimension::D2,
            ),
            binding::texture(
                2,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Float { filterable: false },
                wgpu::TextureViewDimension::D2,
            ),
            binding::uniform(1, wgpu::ShaderStages::FRAGMENT, exposure::SAMPLE_BYTES),
        ];
        if filtered {
            entries.extend([
                binding::sampler(
                    3,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::SamplerBindingType::Filtering,
                ),
                binding::uniform(4, wgpu::ShaderStages::FRAGMENT, LENS_BYTES),
            ]);
        }
        if glow {
            entries.extend(Glow::layout(5));
        }
        if matches!(text, Text::Made(_)) {
            entries.extend(picture_layout());
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("synthetic display layout"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("synthetic display"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        // A cold, explicit Mac qualification fixture uses this same final output,
        // tap and presentation binding. It changes only the authored diagnostic pixels.
        #[cfg(target_os = "macos")]
        let pattern = mac_backing_grid_requested();
        #[cfg(not(target_os = "macos"))]
        let pattern = false;
        let shader = if let Text::Lens(text) | Text::Made(text) = text {
            crate::shaders::compile_effect(device, "display through a lens", text)
        } else if pattern {
            crate::features::programs::Shader::DisplayPattern
                .compile(device, "synthetic authored SDR display")
        } else if glow {
            crate::features::programs::Shader::DisplayGlow
                .compile(device, "synthetic authored SDR display")
        } else {
            crate::features::programs::Shader::Display
                .compile(device, "synthetic authored SDR display")
        };
        let pipeline = display_pipeline(
            device,
            &shader,
            &pipeline_layout,
            "prepared synthetic tone encode role",
        );
        let edr = (cfg!(target_os = "macos") && !pattern)
            .then(|| edr::EdrTone::prepare(device, &shader, &layout, "edr_vertex", "edr_fragment"));
        Self {
            pipeline,
            layout: layout.into_raw(),
            edr,
        }
    }

    pub(super) fn bind(
        &self,
        device: &wgpu::Device,
        views: PreToneViews<'_>,
        lens: &[wgpu::BindGroupEntry<'_>],
        record: bool,
    ) -> ToneInput {
        let mut extra = lens.to_vec();
        extra.extend(views.glow.iter().flat_map(|glow| glow.entries(5)));
        let groups = views.exposure.each_ref().map(|exposure| {
            prepare_group(
                device,
                &self.layout,
                views.colour,
                views.motion,
                exposure,
                &extra,
            )
        });
        let sdr_draws = record.then(|| {
            groups.each_ref().map(|group| {
                crate::command_recording::fullscreen_bundle(
                    device,
                    "SDR tone draw",
                    &[Some(OUTPUT_FORMAT)],
                    None,
                    &self.pipeline,
                    &[group],
                )
            })
        });
        let edr_draws = self.edr.as_ref().filter(|_| record).map(|tone| {
            groups
                .each_ref()
                .map(|group| tone.prepare_draw(device, group))
        });
        ToneInput {
            groups,
            sdr_draws,
            edr_draws,
        }
    }

    pub(super) fn write_headroom(&self, queue: &wgpu::Queue, headroom: f32) {
        if let Some(edr) = &self.edr {
            edr.write_headroom(queue, headroom);
        }
    }

    pub(super) fn edr<'a>(
        &'a self,
        bound: &'a ToneInput,
        generation: u64,
        side: usize,
    ) -> Option<(&'a edr::EdrTone, edr::Input<'a>)> {
        let draw = bound.edr_draws.as_ref().map(|draws| &draws[side]);
        Some((self.edr.as_ref()?, (generation, &bound.groups[side], draw)))
    }

    pub(super) fn draw(
        &self,
        bound: &ToneInput,
        draws: &crate::device::draws::DrawCounts,
        pass: &mut wgpu::RenderPass<'_>,
        side: usize,
    ) {
        crate::command_recording::draw_fullscreen(
            draws,
            pass,
            &self.pipeline,
            &[&bound.groups[side]],
            bound.sdr_draws.as_ref().map(|draws| &draws[side]),
        );
    }
}

fn display_pipeline(
    device: &crate::device::PipelineDevice,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
) -> crate::device::RenderPipeline {
    display_pipeline_entry(device, shader, layout, label, "fragment")
}

pub(super) fn display_pipeline_entry(
    device: &crate::device::PipelineDevice,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    entry: &str,
) -> crate::device::RenderPipeline {
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: OUTPUT_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn prepare_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    scene: &wgpu::TextureView,
    motion: &wgpu::TextureView,
    exposure: &wgpu::Buffer,
    lens: &[wgpu::BindGroupEntry<'_>],
) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::TextureView(motion),
        },
        wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(scene),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: exposure,
                offset: 0,
                size: wgpu::BufferSize::new(exposure::SAMPLE_BYTES),
            }),
        },
    ];
    entries.extend_from_slice(lens);
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("synthetic display inputs"),
        layout,
        entries: &entries,
    })
}

#[cfg(test)]
mod samples {
    use super::{Tone, prepare_group};

    impl Tone {
        pub(in crate::synthetic::display) fn reference_layout(&self) -> &wgpu::BindGroupLayout {
            &self.layout
        }

        pub(in crate::synthetic::display) fn sample(
            &self,
            device: &wgpu::Device,
            view: &wgpu::TextureView,
            exposure: &wgpu::Buffer,
        ) -> (&wgpu::RenderPipeline, wgpu::BindGroup) {
            let group = prepare_group(device, &self.layout, view, view, exposure, &[]);
            (&self.pipeline, group)
        }
    }
}
