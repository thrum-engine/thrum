//! The contribution that draws airborne weather over the finished scene:
//! volumetric fog/mist with sun shafts, rain streaks/splashes/veils, falling snow,
//! wind-blown spindrift, saltating sand/dust, tumbling leaves, and branching lightning bolts.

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
/// The name of the control by which fewer drops/particles fall on a device that cannot keep up.
const DROPS: &str = "rain.drops_percent";

/// Rain boxes (0..2) and splashes/eave-drips (3).
pub(super) const MOST: [u32; 4] = [14_000, 16_000, 16_000, 6_000];
pub(super) const FIRST: [u32; 4] = [0, 16_384, 32_768, 49_152];
pub(super) const VEIL: u32 = 65_536;

/// Snow boxes (0..2) and wind-blown ground spindrift (3).
pub(super) const SNOW_FIRST: [u32; 4] = [65_537, 81_921, 98_305, 114_689];
pub(super) const SNOW_MOST: [u32; 4] = [8_500, 10_000, 10_000, 1_500];

/// Wind-driven saltating sand & airborne dust streaks.
pub(super) const SAND_FIRST: u32 = 118_785;
pub(super) const SAND_MOST: u32 = 2_400;

/// Wind-blown tumbling forest leaves.
pub(super) const LEAVES_FIRST: u32 = 126_977;
pub(super) const LEAVES_MOST: u32 = 1_600;

/// Procedural branching cloud-to-ground lightning bolt segments.
pub(super) const BOLT_FIRST: u32 = 131_073;
pub(super) const BOLT_SEGMENTS: u32 = 128;

pub(super) const FLAG_VEIL: u8 = 1 << 0;
pub(super) const FLAG_RAIN: u8 = 1 << 1;
pub(super) const FLAG_SNOW: u8 = 1 << 2;
pub(super) const FLAG_SPINDRIFT: u8 = 1 << 3;
pub(super) const FLAG_SAND: u8 = 1 << 4;
pub(super) const FLAG_LEAVES: u8 = 1 << 5;
pub(super) const FLAG_BOLT: u8 = 1 << 6;

#[derive(Clone, Copy, Default)]
pub(super) struct ActiveDraws {
    flags: u8,
    tier_percent: u32,
}

impl ActiveDraws {
    pub(super) const fn has(self, flag: u8) -> bool {
        (self.flags & flag) != 0
    }
}

/// Decide which airborne weather sub-passes should run for a uniform record.
pub(super) fn active_draws(falling: &Falling) -> ActiveDraws {
    let wind_speed = falling.wind_meta[0].hypot(falling.wind_meta[1]);
    let rain = falling.goes[3] > 0.002;
    let snow = falling.snow_goes[3] > 0.002;
    let spindrift = (falling.medium[2] > 0.35 && wind_speed > 7.5)
        || (falling.snow_goes[3] > 0.35 && wind_speed > 8.5);
    let fog = falling.medium[0] > 0.005;
    let dust = falling.medium[1] > 0.01;
    let leaves = falling.medium[3] > 0.02;
    let flash = falling.bolt[3] > super::BOLT_MIN_INTENSITY;
    let bolt = flash && falling.bolt_meta[1] != 0;
    let veil = rain || snow || fog || dust || flash;
    let tier_percent = falling.bolt_meta[3].clamp(10, 100);
    let mut flags = 0_u8;
    if veil {
        flags |= FLAG_VEIL;
    }
    if rain {
        flags |= FLAG_RAIN;
    }
    if snow {
        flags |= FLAG_SNOW;
    }
    if spindrift {
        flags |= FLAG_SPINDRIFT;
    }
    if dust {
        flags |= FLAG_SAND;
    }
    if leaves {
        flags |= FLAG_LEAVES;
    }
    if bolt {
        flags |= FLAG_BOLT;
    }
    ActiveDraws {
        flags,
        tier_percent,
    }
}

pub(super) struct Drawer {
    shared: Shared,
    quality: QualitySettings,
    gpu: Option<Gpu>,
    active: ActiveDraws,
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
    [
        lent,
        include_str!("particles.wgsl"),
        include_str!("veil_bolt.wgsl"),
    ]
    .join("\n")
}

impl Drawer {
    pub(super) fn new(shared: Shared) -> Self {
        Self {
            shared,
            quality: QualitySettings::new(vec![QualityKnob {
                name: DROPS.into(),
                effect: "Parts of a hundred of the weather particles and splashes that are drawn",
                value: 100,
                range: 10..=100,
                invalidation: QualityInvalidation::None,
                governor_steps: Some([100, 60, 30]),
            }])
            .expect("one control inside its range"),
            gpu: None,
            active: ActiveDraws::default(),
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
            "airborne weather needs a scene with a sky",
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
                    // What is behind airborne particles keeps the motion it has.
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
        self.active = if let Some(mut falling) = falling {
            let active = active_draws(&falling);
            if let Some(gpu) = &self.gpu {
                #[expect(clippy::cast_precision_loss, reason = "a picture's height in pixels")]
                let pixel = 1.0 / frame.render_extent[1].max(1) as f32;
                falling.air[3] = pixel;
                gpu.queue
                    .write_buffer(&gpu.falling, 0, bytemuck::bytes_of(&falling));
            }
            active
        } else {
            ActiveDraws::default()
        };
    }

    fn after_opaque_runs(&self, _: usize, _: &ContributionFrame) -> bool {
        self.active.flags != 0
    }

    fn draw_after_opaque(&self, _: usize, pass: &mut wgpu::RenderPass<'_>, _: &ContributionFrame) {
        let Some(gpu) = &self.gpu else {
            return;
        };
        let a = self.active;
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(3, &gpu.group, &[]);
        // Draw far volumetric veil first, then bolts, then near airborne particles over it.
        if a.has(FLAG_VEIL) {
            pass.draw(0..4, VEIL..VEIL + 1);
        }
        if a.has(FLAG_BOLT) {
            pass.draw(0..4, BOLT_FIRST..BOLT_FIRST + BOLT_SEGMENTS);
        }
        let share = (self.quality.knobs()[0].value * a.tier_percent / 100).clamp(10, 100);
        if a.has(FLAG_RAIN) {
            for (first, most) in FIRST.into_iter().zip(MOST) {
                pass.draw(0..4, first..first + most * share / 100);
            }
        }
        if a.has(FLAG_SNOW) {
            for index in 0..3 {
                let first = SNOW_FIRST[index];
                let count = SNOW_MOST[index] * share / 100;
                pass.draw(0..4, first..first + count);
            }
        }
        if a.has(FLAG_SPINDRIFT) {
            let count = SNOW_MOST[3] * share / 100;
            pass.draw(0..4, SNOW_FIRST[3]..SNOW_FIRST[3] + count);
        }
        if a.has(FLAG_SAND) {
            let count = SAND_MOST * share / 100;
            pass.draw(0..4, SAND_FIRST..SAND_FIRST + count);
        }
        if a.has(FLAG_LEAVES) {
            let count = LEAVES_MOST * share / 100;
            pass.draw(0..4, LEAVES_FIRST..LEAVES_FIRST + count);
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
