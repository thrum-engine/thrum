//! The contribution that draws falling drops and their splashes over the finished scene.
use std::sync::PoisonError;

use thrum_render::{
    binding,
    contribution::{
        AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass, ContributionFrame, ContributionPasses,
        EffectCadence, EffectGraph, QualityError, QualityInvalidation, QualityKnob,
        QualitySettings, SceneContribution, SceneDrawStage, SceneSurface,
    },
    memory::MemoryHeld,
    runtime::{FrameError, RenderPipeline},
    timing::{ContributedPass, PassOwners},
};

use super::{Falling, Shared};

pub(super) const PASS: &str = "falling rain";
/// The name of the control by which fewer drops fall, on a device that cannot keep up.
const DROPS: &str = "rain.drops_percent";
/// The drops of each box as it rains hardest, and the splashes. The shader leaves out what a lighter
/// rain has not.
pub(super) const MOST: [u32; 4] = [14_000, 16_000, 16_000, 6_000];
/// Where each kind begins among the instances, as the shader has it, and the veil of the rain that is too
/// far off to be seen as drops.
pub(super) const FIRST: [u32; 4] = [0, 16_384, 32_768, 49_152];
pub(super) const VEIL: u32 = 65_536;

pub(super) struct Drawer {
    shared: Shared,
    quality: QualitySettings,
    gpu: Option<Gpu>,
    /// Whether it rains in this picture.
    falls: bool,
}

/// What a device holds.
struct Gpu {
    queue: wgpu::Queue,
    pipeline: RenderPipeline,
    falling: wgpu::Buffer,
    group: wgpu::BindGroup,
}

fn pass() -> AfterOpaquePass {
    AfterOpaquePass {
        name: PASS.into(),
        kind: AfterOpaqueKind::LitRender,
        cadence: EffectCadence::Skippable,
        accesses: Vec::new(),
        depth: true,
        write_depth: false,
        refraction: false,
        images: AfterOpaqueImages::None,
    }
}

/// The shader. The `lent` part is the scene's own.
pub(super) fn source(lent: &str) -> String {
    [lent, include_str!("drops.wgsl")].join("\n")
}

impl Drawer {
    pub(super) fn new(shared: Shared) -> Self {
        Self {
            shared,
            quality: QualitySettings::new(vec![QualityKnob {
                name: DROPS.into(),
                effect: "Parts of a hundred of the falling drops and splashes that are drawn",
                value: 100,
                range: 10..=100,
                invalidation: QualityInvalidation::None,
                governor_steps: Some([100, 60, 30]),
            }])
            .expect("one control inside its range"),
            gpu: None,
            falls: false,
        }
    }

    fn prepare(surface: &SceneSurface<'_>) -> Result<Gpu, FrameError> {
        let device = surface.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(PASS),
            entries: &[binding::uniform(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                size_of::<Falling>() as u64,
            )],
        });
        let light = surface.late_light_source().ok_or(FrameError::InvalidState(
            "falling rain needs a scene with a sky",
        ))?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(PASS),
            source: wgpu::ShaderSource::Wgsl(source(&light).into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(PASS),
            bind_group_layouts: &[
                Some(surface.view_layout),
                Some(surface.light_layout),
                Some(&pass().input_layout(device)),
                Some(&layout),
            ],
            immediate_size: 0,
        });
        let [colour, motion, reactive] = surface.color_formats;
        let over = |format, write_mask| {
            Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask,
            })
        };
        let pipeline = device.render(&wgpu::RenderPipelineDescriptor {
            label: Some(PASS),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("drop_vertex"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("drop_fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[
                    over(colour, wgpu::ColorWrites::COLOR),
                    // What is behind a drop keeps the motion it has.
                    over(motion, wgpu::ColorWrites::empty()),
                    over(reactive, wgpu::ColorWrites::ALL),
                ],
            }),
            multiview_mask: None,
            cache: None,
        });
        let falling = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(PASS),
            size: size_of::<Falling>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(PASS),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: falling.as_entire_binding(),
            }],
        });
        Ok(Gpu {
            queue: surface.queue.clone(),
            pipeline,
            falling,
            group,
        })
    }
}

impl SceneContribution for Drawer {
    fn pass_owners(&self, pass: ContributedPass) -> PassOwners {
        match pass {
            ContributedPass::Upload | ContributedPass::AfterOpaque(_) => {
                PassOwners::system("weather")
            }
            // It draws in a pass of its own, never in the scene's.
            _ => PassOwners::none(),
        }
    }

    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: false,
        }
    }

    fn draw_stages(&self) -> Vec<SceneDrawStage> {
        Vec::new()
    }

    fn effect_graph(&self) -> EffectGraph {
        EffectGraph {
            late_sun_visibility: true,
            after_opaque: vec![pass()],
            ..EffectGraph::default()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<thrum_render::contribution::ContributionCandidate, FrameError> {
        let gpu = Self::prepare(surface)?;
        Ok(thrum_render::contribution::ContributionCandidate::new(
            self.passes(),
            self.effect_graph(),
            move |drawer: &mut Self| drawer.gpu = Some(gpu),
        ))
    }

    fn rebuild(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        self.gpu = Some(Self::prepare(surface)?);
        Ok(())
    }

    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        let falling = *self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        self.falls = falling.is_some();
        if let (Some(gpu), Some(mut falling)) = (&self.gpu, falling) {
            #[expect(clippy::cast_precision_loss, reason = "a picture's height in pixels")]
            let pixel = 1.0 / frame.render_extent[1].max(1) as f32;
            falling.air[3] = pixel;
            gpu.queue
                .write_buffer(&gpu.falling, 0, bytemuck::bytes_of(&falling));
        }
    }

    fn after_opaque_runs(&self, _: usize, _: &ContributionFrame) -> bool {
        self.falls
    }

    fn draw_after_opaque(&self, _: usize, pass: &mut wgpu::RenderPass<'_>, _: &ContributionFrame) {
        if let Some(gpu) = &self.gpu {
            pass.set_pipeline(&gpu.pipeline);
            pass.set_bind_group(3, &gpu.group, &[]);
            // What is near is drawn over what is far.
            pass.draw(0..4, VEIL..VEIL + 1);
            let share = self.quality.knobs()[0].value;
            for (first, most) in FIRST.into_iter().zip(MOST) {
                pass.draw(0..4, first..first + most * share / 100);
            }
        }
    }

    fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.quality.knobs().to_vec()
    }

    fn set_quality_knob(&mut self, name: &str, value: u32) -> Result<(), QualityError> {
        self.quality.set(name, value)
    }

    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        self.quality.commit()
    }

    fn memory(&self) -> Vec<MemoryHeld> {
        let parts = self.gpu.iter();
        vec![MemoryHeld {
            owner: "weather".into(),
            parts: parts.map(|gpu| (PASS.into(), gpu.falling.size())).collect(),
            missing: None,
        }]
    }
}
