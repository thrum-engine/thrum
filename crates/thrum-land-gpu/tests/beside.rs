//! A part of a scene that asks for a view beside the picture and lays it over the picture.
use std::sync::{Arc, Mutex};

use thrum_render::{
    contribution::{
        ContributionFrame, ContributionPasses, FeatureEntry, SceneSurface, SecondaryView,
        SecondaryViewRequest, SecondaryViewSlot,
    },
    runtime::{FrameError, RenderPipeline},
};

/// What the next picture shows, or none for the scene's own.
pub(crate) type Asked = Arc<Mutex<Option<SecondaryViewRequest>>>;

#[derive(Default)]
pub(crate) struct Beside {
    pub(crate) asked: Asked,
    drawn: Option<(SecondaryView, RenderPipeline, wgpu::BindGroup)>,
}

const OVER: &str = "
@group(0) @binding(0) var beside: texture_2d<f32>;
@vertex fn whole(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return vec4(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0, 0.5, 1.0);
}
@fragment fn over(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(beside, vec2<i32>(at.xy), 0);
}
";

impl thrum_render::contribution::RenderFeature for Beside {
    type ViewState = ();
    fn capabilities(&self) -> thrum_render::contribution::FeatureCapabilities {
        use thrum_render::contribution::{
            FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Additional,
            shadows: ShadowCapability::None,
            views: ViewSupport::Producer,
            ray_instances: false,
        }
    }
    fn exchange_view(&mut self, (): &mut Self::ViewState) {}
}

impl thrum_render::contribution::FeatureDraw for Beside {
    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some((_, pipeline, bound)) = &self.drawn
            && self.asked.lock().expect("asked").is_some()
        {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bound, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
impl thrum_render::contribution::FeatureLate for Beside {}
impl thrum_render::contribution::FeaturePicking for Beside {}
impl thrum_render::contribution::FeatureShadows for Beside {}
impl thrum_render::contribution::FeatureCameras for Beside {
    fn secondary_view_slots(&self) -> Vec<SecondaryViewSlot> {
        vec![SecondaryViewSlot::new(1.0).expect("a slot")]
    }
}
impl thrum_render::contribution::FeatureEffects for Beside {}
impl thrum_render::contribution::FeatureQuality for Beside {}
impl FeatureEntry for Beside {
    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: false,
        }
    }

    fn rebuild(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        let device = surface.device;
        let view = surface.secondary_views[0].clone();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(OVER.into()),
        });
        let entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[entry],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&group)],
            immediate_size: 0,
        });
        let targets: Vec<_> = (0..)
            .zip(&surface.color_formats)
            .map(|(place, &format)| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: if place == 0 {
                        wgpu::ColorWrites::ALL
                    } else {
                        wgpu::ColorWrites::empty()
                    },
                })
            })
            .collect();
        let pipeline = device.render(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("whole"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: surface.depth_format,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("over"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let bound = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &group,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view.colour()),
            }],
        });
        self.drawn = Some((view, pipeline, bound));
        Ok(())
    }

    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {
        let asked = *self.asked.lock().expect("asked");
        if let (Some((view, ..)), Some(asked)) = (&self.drawn, asked) {
            view.request(&asked).expect("the camera's own upright");
        }
    }
}

/// Rebuilding the ground creates the five grass compute pipelines, the soil
/// and paint programs and the draw layouts for both cameras before any upload.
#[test]
fn grass_and_ground_layouts_fit_the_main_and_secondary_views() {
    use thrum_land_gpu::{Feed, Ground};
    use thrum_render::{
        atmosphere::SunOpticalDepth,
        capabilities::{AmbientOcclusionMethod, AmbientOcclusionRequest},
        contribution::FeatureTable,
        synthetic::Rain,
    };
    use thrum_test_support::frame::fixture::{
        Clock, QUERY_EXTENT, check_portable_layouts, query_host_with,
    };

    check_portable_layouts(|device, queue, caps| {
        let (mut host, _target) = query_host_with(
            device,
            queue,
            caps,
            Clock::new(false),
            QUERY_EXTENT,
            |scene, sky| {
                scene.sun_shadows = true;
                scene.sun_optical_depth =
                    Some(SunOpticalDepth::gpu_target([64; 2], 1).expect("clouds"));
                scene.ambient_occlusion = AmbientOcclusionRequest::Radius {
                    metres: 1.0,
                    preferred: AmbientOcclusionMethod::ScreenSpace,
                };
                scene.sky_overlay = true;
                scene.rain = Some([0..1, 1..1]);
                scene.view = scene
                    .view
                    .with_rain(Some(Rain {
                        wet: 1.0,
                        falling: 0.6,
                        ..Rain::default()
                    }))
                    .expect("rain on the grass");
                sky.with_view_volume()
            },
        );
        let ground = Ground::new(Feed::default());
        let both = FeatureTable::new(vec![Box::new(ground), Box::new(Beside::default())]);
        host.set_scene_contribution(Box::new(both))
            .expect("ground and its mirror");
    });
}
