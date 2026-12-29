use super::{BYTES, DRAW, Glass, HEIGHT, History, SceneSurface, WET, WIDTH};
use thrum_render::{
    binding,
    runtime::{PipelineDevice, RenderPipeline},
};
use wgpu::{ShaderStages as Stage, TextureFormat};

const FORMAT: TextureFormat = TextureFormat::Rgba16Float;

fn capture_group(
    device: &PipelineDevice,
    layout: &wgpu::BindGroupLayout,
    history: &History,
    state: &wgpu::Buffer,
    light: &wgpu::Texture,
) -> wgpu::BindGroup {
    let [mut header, mut coverage] = history.entries();
    header.binding = 1;
    coverage.binding = 2;
    let view = light.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(WET),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: state.as_entire_binding(),
            },
            header,
            coverage,
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    })
}

impl Glass {
    /// Keep pipeline compilation on the device. A camera owns its water
    /// on the lens, both wet pages and the light refracted through it.
    pub(crate) fn fork(&self, device: &PipelineDevice, history: &History) -> Self {
        let (state, light) = targets(device);
        Self {
            capture: capture_group(device, &self.layout, history, &state, &light),
            image: image_group(device, &self.image_layout, &light),
            state,
            light,
            wet: self.wet.clone(),
            refract: self.refract.clone(),
            draw: self.draw.clone(),
            layout: self.layout.clone(),
            image_layout: self.image_layout.clone(),
            accepted: None,
            recorded: None,
            side: 0,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn resize_reader(
        &self,
    ) -> impl FnOnce(&PipelineDevice, &History) -> wgpu::BindGroup + use<> {
        let layout = self.layout.clone();
        let state = self.state.clone();
        let light = self.light.clone();
        move |device, history| capture_group(device, &layout, history, &state, &light)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn install_reader(&mut self, group: wgpu::BindGroup) {
        self.capture = group;
        self.accepted = None;
    }

    pub(crate) fn new(surface: &SceneSurface<'_>, history: &History) -> Self {
        let device = surface.device;
        let (state, light) = targets(device);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(WET),
            entries: &[
                binding::storage(0, Stage::COMPUTE, false, BYTES),
                binding::storage(1, Stage::COMPUTE, true, 16),
                binding::texture(
                    2,
                    Stage::COMPUTE,
                    wgpu::TextureSampleType::Float { filterable: false },
                    wgpu::TextureViewDimension::D2Array,
                ),
                binding::storage_texture(
                    3,
                    Stage::COMPUTE,
                    wgpu::StorageTextureAccess::WriteOnly,
                    FORMAT,
                    wgpu::TextureViewDimension::D2,
                ),
            ],
        });
        let capture = capture_group(device, &layout, history, &state, &light);
        let source = format!(
            "const DRAIN: f32 = {:?};\nconst CONTACT_REACH: f32 = {:?};\n{}",
            super::DRAIN,
            super::CONTACT_REACH,
            include_str!("../glass.wgsl")
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(WET),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let inputs = Self::pass(true).input_layout(device);
        let compute_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(WET),
            bind_group_layouts: &[Some(surface.view_layout), Some(&inputs), Some(&layout)],
            immediate_size: 0,
        });
        let build = |name| {
            device.compute(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&compute_layout),
                module: &shader,
                entry_point: Some(name),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
        };
        let (draw, image, image_layout) = composite(surface, &light, &shader);
        Self {
            state,
            light,
            wet: build("wet_glass"),
            refract: build("refract_glass"),
            draw,
            capture,
            image,
            layout: layout.into_raw(),
            image_layout,
            accepted: None,
            recorded: None,
            side: 0,
        }
    }
}

fn composite(
    surface: &SceneSurface<'_>,
    light: &wgpu::Texture,
    shader: &wgpu::ShaderModule,
) -> (RenderPipeline, wgpu::BindGroup, wgpu::BindGroupLayout) {
    let device = surface.device;
    let sample = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(DRAW),
        entries: &[
            binding::texture(
                4,
                Stage::FRAGMENT,
                wgpu::TextureSampleType::Float { filterable: true },
                wgpu::TextureViewDimension::D2,
            ),
            binding::sampler(5, Stage::FRAGMENT, wgpu::SamplerBindingType::Filtering),
        ],
    });
    let image = image_group(device, &sample, light);
    let inputs = Glass::pass(false).input_layout(device);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(DRAW),
        bind_group_layouts: &[Some(surface.view_layout), Some(&inputs), Some(&sample)],
        immediate_size: 0,
    });
    let maximum = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Max,
    };
    let [colour, motion, reactive] = surface.color_formats;
    let target = |format, blend, write_mask| {
        Some(wgpu::ColorTargetState {
            format,
            blend,
            write_mask,
        })
    };
    let pipeline = device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(DRAW),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("glass_vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0=>Uint32],
            })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("glass_fragment"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[
                target(
                    colour,
                    Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    wgpu::ColorWrites::COLOR,
                ),
                target(motion, None, wgpu::ColorWrites::empty()),
                target(
                    reactive,
                    Some(wgpu::BlendState {
                        color: maximum,
                        alpha: maximum,
                    }),
                    wgpu::ColorWrites::RED,
                ),
            ],
        }),
        multiview_mask: None,
        cache: None,
    });
    (pipeline, image, sample.into_raw())
}

fn targets(device: &PipelineDevice) -> (wgpu::Buffer, wgpu::Texture) {
    let state = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(WET),
        size: BYTES,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::VERTEX
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let light = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(DRAW),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    (state, light)
}

fn image_group(
    device: &PipelineDevice,
    layout: &wgpu::BindGroupLayout,
    light: &wgpu::Texture,
) -> wgpu::BindGroup {
    let view = light.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(DRAW),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    })
}
