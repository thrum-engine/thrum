//! Submitted soft Sun visibility for the opaque forward pass.
use crate::light_group as slots;
use crate::synthetic::forward::cache::HistoryLights;
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use super::ambient;
use crate::binding;
use crate::device::PipelineDevice;
use crate::graph::{
    Access, AccessKind, FrameGraph, GraphTextures, PassBody, PassScope, PipelineKey, ResourceId,
    ResourceScope,
};
use crate::pass_key::{PassKey, PipelineRole};
use crate::records::SoftSunFrame;
use crate::resources::quality::{QualityError, QualityInvalidation, QualityKnob, QualitySettings};
use crate::synthetic::history_images::{
    HistoryImage, descriptor, frame_parameters, sampled, view_entry, write,
};
use crate::{
    error::RenderError,
    synthetic::{recording::PassRecording, view::SyntheticView},
};

use super::program::SOFT_TILE as TILE;
const RAY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Uint;
const SAMPLES: HistoryImage = HistoryImage::new(0x5355, wgpu::TextureFormat::Rgba32Uint);
const VALUES: HistoryImage = HistoryImage::new(0x5356, wgpu::TextureFormat::Rgba16Float);
const FRAME_BYTES: u64 = size_of::<SoftSunFrame>() as u64;
const FLOAT: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: false };
const UINT: wgpu::TextureSampleType = wgpu::TextureSampleType::Uint;
const COMPUTE: wgpu::ShaderStages = wgpu::ShaderStages::COMPUTE;
const FRAGMENT: wgpu::ShaderStages = wgpu::ShaderStages::FRAGMENT;

use crate::pass_key::stages::COMBINED_TRACE;
pub(in crate::synthetic) use crate::pass_key::stages::SoftSunStage as Stage;

impl Stage {
    const fn entry(self) -> &'static str {
        match self {
            Self::Trace => "trace_sun",
            Self::Reduce => "reduce_sun",
            Self::Accumulate => "accumulate_sun",
            Self::Filter => "filter_sun",
        }
    }
}

#[derive(Clone)]
pub(in crate::synthetic) struct SoftPipelines {
    pipelines: [crate::device::ComputePipeline; 4],
    inputs: [wgpu::BindGroupLayout; 4],
    structure: wgpu::BindGroupLayout,
    combined: Option<crate::device::ComputePipeline>,
}

pub(in crate::synthetic) struct SoftSun {
    pipelines: SoftPipelines,
    settings: QualitySettings,
    submitted: Option<SoftSample>,
    pending: Option<SoftSample>,
    phase: u32,
    directions: VecDeque<glam::Vec3>,
}

struct SoftSample {
    target: Arc<()>,
    drawn: [u32; 2],
    direction: glam::Vec3,
    valid: bool,
}

pub(in crate::synthetic) struct SoftResources {
    rays: ResourceId,
    tiles: ResourceId,
}

pub(in crate::synthetic) struct SoftTarget {
    history: SoftHistory,
    uniform: wgpu::Buffer,
    rays: wgpu::TextureView,
    tiles: wgpu::TextureView,
    groups: [[wgpu::BindGroup; 2]; 4],
    lights: HistoryLights,
}

impl SoftTarget {
    pub(in crate::synthetic) fn tally(&self, tally: &mut crate::memory::MemoryTally) {
        for view in self.history.values.iter().chain(&self.history.samples) {
            tally.texture("soft Sun shadow history", view.texture());
        }
    }
}

#[derive(Clone)]
struct SoftHistory {
    identity: Arc<()>,
    values: [wgpu::TextureView; 2],
    samples: [wgpu::TextureView; 2],
}

impl SoftPipelines {
    fn new(device: &PipelineDevice, ambient: Option<&ambient::Pipelines>) -> Self {
        let uniform = binding::uniform(0, COMPUTE, FRAME_BYTES);
        let depth = sampled(1, COMPUTE, wgpu::TextureSampleType::Depth);
        let rays = sampled(4, COMPUTE, UINT);
        let entries = [
            vec![
                uniform,
                depth,
                binding::uniform(2, COMPUTE, crate::abi::light::DIRECTIONAL_BYTES),
                write(3, RAY_FORMAT),
            ],
            vec![uniform, rays, write(5, RAY_FORMAT)],
            vec![
                uniform,
                depth,
                rays,
                sampled(6, COMPUTE, UINT),
                sampled(7, COMPUTE, FLOAT),
                sampled(8, COMPUTE, UINT),
                SAMPLES.write(9),
            ],
            vec![uniform, depth, sampled(10, COMPUTE, UINT), VALUES.write(11)],
        ];
        let inputs = Stage::ALL.map(|stage| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(stage.name()),
                entries: &entries[stage as usize],
            })
        });
        let structure = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("traced Sun visibility structure"),
            entries: &[binding::acceleration_structure(15, COMPUTE)],
        });
        let shader =
            crate::features::programs::Shader::SoftSun.compile(device, "traced Sun visibility");
        let pipelines = Stage::ALL.map(|stage| {
            let groups: [Option<&wgpu::BindGroupLayout>; 2] =
                [Some(&inputs[stage as usize]), Some(&structure)];
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(stage.name()),
                bind_group_layouts: &groups[..if matches!(stage, Stage::Trace) { 2 } else { 1 }],
                immediate_size: 0,
            });
            device.compute(&wgpu::ComputePipelineDescriptor {
                label: Some(stage.name()),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(stage.entry()),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
        });
        let combined = ambient.map(|ambient| {
            let shader = crate::features::programs::Shader::CombinedVisibility
                .compile(device, COMBINED_TRACE);
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(COMBINED_TRACE),
                bind_group_layouts: &[
                    Some(&inputs[Stage::Trace as usize]),
                    Some(&structure),
                    Some(ambient.trace_layout()),
                ],
                immediate_size: 0,
            });
            device.compute(&wgpu::ComputePipelineDescriptor {
                label: Some(COMBINED_TRACE),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some("trace_sun_and_ambient"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
        });
        Self {
            pipelines,
            inputs: inputs.map(crate::device::PipelineInput::into_raw),
            structure: structure.into_raw(),
            combined,
        }
    }

    fn bind_inputs(
        &self,
        device: &wgpu::Device,
        (uniform, rays, tiles, history): (
            &wgpu::Buffer,
            &wgpu::TextureView,
            &wgpu::TextureView,
            &SoftHistory,
        ),
        depth: &wgpu::TextureView,
        motion: &wgpu::TextureView,
        directional: &wgpu::Buffer,
    ) -> [[wgpu::BindGroup; 2]; 4] {
        Stage::ALL.map(|stage| {
            std::array::from_fn(|read| {
                let write = 1 - read;
                let mut entries = vec![wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }];
                entries.extend(match stage {
                    Stage::Trace => vec![
                        view_entry(1, depth),
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: directional.as_entire_binding(),
                        },
                        view_entry(3, rays),
                    ],
                    Stage::Reduce => vec![view_entry(4, rays), view_entry(5, tiles)],
                    Stage::Accumulate => vec![
                        view_entry(1, depth),
                        view_entry(4, rays),
                        view_entry(6, tiles),
                        view_entry(7, motion),
                        view_entry(8, &history.samples[read]),
                        view_entry(9, &history.samples[write]),
                    ],
                    Stage::Filter => vec![
                        view_entry(1, depth),
                        view_entry(10, &history.samples[write]),
                        view_entry(11, &history.values[write]),
                    ],
                });
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(stage.name()),
                    layout: &self.inputs[stage as usize],
                    entries: &entries,
                })
            })
        })
    }

    pub(in crate::synthetic) fn bind_structure(
        &self,
        device: &wgpu::Device,
        tlas: &wgpu::Tlas,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("traced Sun visibility structure"),
            layout: &self.structure,
            entries: &[wgpu::BindGroupEntry {
                binding: 15,
                resource: tlas.as_binding(),
            }],
        })
    }

    pub(in crate::synthetic) fn light_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
        [
            binding::uniform(slots::SOFT_FRAME, FRAGMENT, FRAME_BYTES),
            sampled(slots::SOFT_VALUES, FRAGMENT, FLOAT),
            sampled(slots::SOFT_SAMPLES, FRAGMENT, UINT),
        ]
    }
}

impl SoftSun {
    pub(in crate::synthetic) fn quality(&self) -> &[QualityKnob] {
        self.settings.knobs()
    }

    pub(in crate::synthetic) fn set_quality(
        &mut self,
        name: &str,
        value: u32,
    ) -> Option<Result<(), QualityError>> {
        self.settings.set_if_known(name, value)
    }

    pub(in crate::synthetic) fn pipelines(&self) -> &SoftPipelines {
        &self.pipelines
    }

    pub(in crate::synthetic) fn for_camera(&self) -> Self {
        Self {
            pipelines: self.pipelines.clone(),
            settings: self.settings.clone(),
            submitted: None,
            pending: None,
            phase: 0,
            directions: VecDeque::new(),
        }
    }

    pub(crate) fn settled(&self, still_frames: u32) -> bool {
        still_frames >= self.settings.knobs()[1].value
    }

    const MAX_SETTLE: u32 = 31;
    pub(in crate::synthetic) const PENUMBRA: &str = "Sun penumbra";
    const SETTLE: &str = "Sun penumbra settle length";
    const DIVE: &str = "Sun penumbra dive limit";
    const RIM: &str = "Sun penumbra rim rays";

    pub(in crate::synthetic) fn new(
        device: &PipelineDevice,
        ambient: Option<&ambient::Pipelines>,
    ) -> Self {
        let knob = |name: &str, effect, value, range, invalidation, governor_steps| QualityKnob {
            name: name.into(),
            effect,
            value,
            range,
            invalidation,
            governor_steps,
        };
        let settings = QualitySettings::new(vec![
            knob(
                Self::PENUMBRA,
                "Trace and filter the Sun disc",
                1,
                0..=1,
                QualityInvalidation::EffectHistory,
                Some([1, 1, 0]),
            ),
            knob(
                Self::SETTLE,
                "Lifetime of a Sun disc sample in submitted frames",
                16,
                1..=Self::MAX_SETTLE,
                QualityInvalidation::EffectHistory,
                None,
            ),
            knob(
                Self::DIVE,
                "Maximum angle below the receiver plane in degrees",
                30,
                1..=89,
                QualityInvalidation::EffectHistory,
                None,
            ),
            knob(
                Self::RIM,
                "Current rim rays used to verify a soft edge",
                4,
                0..=4,
                QualityInvalidation::None,
                Some([4, 2, 2]),
            ),
        ])
        .expect("valid Sun penumbra controls");
        Self {
            pipelines: SoftPipelines::new(device, ambient),
            settings,
            submitted: None,
            pending: None,
            phase: 0,
            directions: VecDeque::with_capacity(Self::MAX_SETTLE as usize),
        }
    }

    pub(in crate::synthetic) fn enabled(&self) -> bool {
        self.settings.knobs()[0].value != 0
    }

    #[cfg(feature = "creation-counters")]
    pub(crate) fn last_valid(&self) -> bool {
        self.submitted.as_ref().is_some_and(|sample| sample.valid)
    }

    fn frame(
        &self,
        view: &SyntheticView,
        previous: &SyntheticView,
        drawn: [u32; 2],
        valid: bool,
        direction: glam::Vec3,
    ) -> SoftSunFrame {
        let now_jitter = if view.raster_jitter_enabled() {
            view.raster_jitter_pixels()
        } else {
            [0.0; 2]
        };
        let old_jitter = if previous.raster_jitter_enabled() {
            previous.raster_jitter_pixels()
        } else {
            [0.0; 2]
        };
        let camera = glam::Vec3::from_array(view.camera_position());
        let relative = (view.raster_projection() * glam::Mat4::from_translation(camera)).inverse();
        let settle = self.settings.knobs()[1].value;
        let radius = crate::shader_constants::SUN_ANGULAR_RADIUS;
        let oldest = self
            .directions
            .get(self.directions.len().min(settle as usize).saturating_sub(1))
            .copied()
            .unwrap_or(direction);
        let sweep = if valid {
            (oldest.distance(direction) / radius).min(1.0)
        } else {
            0.0
        };
        SoftSunFrame {
            inverse: relative.to_cols_array_2d(),
            previous: previous.view_proj_columns(),
            camera: camera.extend(0.0).to_array(),
            extent: drawn,
            jitter_delta: [old_jitter[0] - now_jitter[0], old_jitter[1] - now_jitter[1]],
            enabled: u32::from(self.enabled()),
            valid: u32::from(valid),
            phase: self.phase,
            settle,
            dive_cosine: (self.settings.knobs()[2].value as f32).to_radians().sin(),
            radius,
            rim_rays: self.settings.knobs()[3].value,
            padding: 0,
            oldest_sun: oldest.extend(sweep).to_array(),
        }
    }

    pub(in crate::synthetic) fn update(
        &mut self,
        queue: &wgpu::Queue,
        target: &SoftTarget,
        (view, previous): (&SyntheticView, &SyntheticView),
        drawn: [u32; 2],
        transform_valid: bool,
        direction: glam::Vec3,
    ) {
        let valid = transform_valid
            && self.submitted.as_ref().is_some_and(|old| {
                old.drawn == drawn && Arc::ptr_eq(&old.target, &target.history.identity)
            });
        queue.write_buffer(
            &target.uniform,
            0,
            bytemuck::bytes_of(&self.frame(view, previous, drawn, valid, direction)),
        );
        self.pending = self.enabled().then(|| SoftSample {
            target: Arc::clone(&target.history.identity),
            drawn,
            direction,
            valid,
        });
    }

    pub(in crate::synthetic) fn commit_settings(&mut self) -> QualityInvalidation {
        let invalidation = self.settings.commit();
        if invalidation != QualityInvalidation::None {
            self.submitted = None;
        }
        invalidation
    }

    pub(in crate::synthetic) fn submitted(&mut self) {
        self.submitted = self.pending.take();
        if self.submitted.as_ref().is_none_or(|sample| !sample.valid) {
            self.directions.clear();
        }
        if let Some(sample) = &self.submitted {
            if self.directions.len() == Self::MAX_SETTLE as usize {
                self.directions.pop_back();
            }
            self.directions.push_front(sample.direction);
        }
        self.phase = self.phase.wrapping_add(1);
    }
}

impl SoftTarget {
    pub(in crate::synthetic) fn light_bindings(
        &self,
        side: usize,
    ) -> [wgpu::BindGroupEntry<'_>; 3] {
        [
            wgpu::BindGroupEntry {
                binding: slots::SOFT_FRAME,
                resource: self.uniform.as_entire_binding(),
            },
            view_entry(slots::SOFT_VALUES, &self.history.values[side]),
            view_entry(slots::SOFT_SAMPLES, &self.history.samples[side]),
        ]
    }

    pub(in crate::synthetic) fn lights(&self) -> &HistoryLights {
        &self.lights
    }
}

impl SoftPipelines {
    pub(in crate::synthetic) fn target(
        &self,
        device: &wgpu::Device,
        textures: &GraphTextures,
        ids: &SoftResources,
        [depth, motion]: [&wgpu::TextureView; 2],
        directional: &wgpu::Buffer,
        extent: [u32; 2],
    ) -> Result<SoftTarget, RenderError> {
        let view = |id| {
            textures
                .texture(id)
                .ok_or(RenderError::GraphPassMismatch)
                .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()))
        };
        let rays = view(&ids.rays)?;
        let tiles = view(&ids.tiles)?;
        let history = SoftHistory {
            identity: Arc::new(()),
            values: VALUES.views(device, "submitted Sun visibility", extent),
            samples: SAMPLES.views(device, "submitted Sun samples", extent),
        };
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("traced Sun visibility frame"),
            size: FRAME_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let groups = self.bind_inputs(
            device,
            (&uniform, &rays, &tiles, &history),
            depth,
            motion,
            directional,
        );
        Ok(SoftTarget {
            history,
            uniform,
            rays,
            tiles,
            groups,
            lights: HistoryLights::new(),
        })
    }
}

pub(in crate::synthetic) fn append(
    key: PipelineKey,
    graph: &mut FrameGraph,
    keys: &mut BTreeSet<PipelineKey>,
    forward_reads: &mut Vec<Access>,
    extent: [u32; 2],
    [depth, motion, light]: [&ResourceId; 3],
    structure: Option<&ResourceId>,
    ambient: Option<Vec<Access>>,
) -> Result<(SoftResources, [usize; 4]), RenderError> {
    let structure = structure.ok_or(RenderError::GraphPassMismatch)?;
    let tiles = graph.resource(descriptor(extent, RAY_FORMAT), ResourceScope::Transient)?;
    let rays = graph.resource(descriptor(extent, RAY_FORMAT), ResourceScope::Transient)?;
    let [history_samples, write_samples] = SAMPLES.declare(graph, key.device_generation, extent)?;
    let [history_values, write_values] = VALUES.declare(graph, key.device_generation, extent)?;
    let params = frame_parameters(graph, FRAME_BYTES)?;
    let read = |id: &ResourceId| Access::new(id.clone(), 0..1, AccessKind::SampledRead);
    let write = |id: &ResourceId| Access::new(id.clone(), 0..1, AccessKind::StorageWrite);
    forward_reads.extend([
        params.clone(),
        read(&history_samples),
        read(&history_values),
    ]);
    let mut ambient = ambient;
    let passes = Stage::ALL.map(|stage| {
        let role = PipelineRole::SoftSun(stage as u32);
        let key = role.key(key);
        keys.insert(key);
        let mut accesses = vec![params.clone()];
        accesses.extend(match stage {
            Stage::Trace => vec![
                read(depth),
                write(&rays),
                Access::new(structure.clone(), 0..1, AccessKind::RayQuery),
                Access::new(
                    light.clone(),
                    0..crate::abi::light::DIRECTIONAL_BYTES,
                    AccessKind::UniformRead,
                ),
            ],
            Stage::Reduce => vec![read(&rays), write(&tiles)],
            Stage::Accumulate => vec![
                read(depth),
                read(motion),
                read(&rays),
                read(&tiles),
                read(&history_samples),
                write(&write_samples),
            ],
            Stage::Filter => vec![read(depth), read(&write_samples), write(&write_values)],
        });
        let mut pass = PassKey::SoftSun(stage);
        if stage == Stage::Trace
            && let Some(access) = ambient.take()
        {
            accesses.extend(access);
            pass = PassKey::CombinedVisibility;
        }
        graph.declare(
            pass,
            PassBody {
                scope: PassScope::View(1),
                pipeline: Some(key),
                accesses,
                external_side_effect: true,
            },
        )
    });
    Ok((SoftResources { rays, tiles }, passes))
}

impl SoftTarget {
    #[cfg(feature = "creation-counters")]
    pub(in crate::synthetic) fn rays(&self) -> &wgpu::Texture {
        self.rays.texture()
    }

    #[cfg(feature = "creation-counters")]
    pub(in crate::synthetic) fn retained(&self, side: usize) -> Option<[&wgpu::Texture; 2]> {
        Some([
            self.history.values.get(side)?.texture(),
            self.history.samples.get(side)?.texture(),
        ])
    }

    pub(in crate::synthetic) fn history_bytes(&self) -> u64 {
        let extent = self.history.values[0].texture().size();
        u64::from(extent.width)
            * u64::from(extent.height)
            * (SAMPLES.bytes_per_pixel() + VALUES.bytes_per_pixel())
    }

    pub(in crate::synthetic) fn share_history(
        &mut self,
        first: &Self,
        device: &wgpu::Device,
        pipelines: &SoftPipelines,
        [depth, motion]: [&wgpu::TextureView; 2],
        directional: &wgpu::Buffer,
    ) {
        self.history.clone_from(&first.history);
        self.groups = pipelines.bind_inputs(
            device,
            (&self.uniform, &self.rays, &self.tiles, &self.history),
            depth,
            motion,
            directional,
        );
        self.lights.invalidate();
    }
}

impl SoftSun {
    pub(in crate::synthetic) fn encode(
        &self,
        target: &SoftTarget,
        stage: Stage,
        read: usize,
        drawn: [u32; 2],
        structure: Option<&wgpu::BindGroup>,
        ambient: Option<&wgpu::BindGroup>,
        recording: PassRecording<'_>,
    ) -> Result<(), RenderError> {
        let mut pass = recording.compute()?;
        if let Some(ambient) = ambient {
            let pipeline = self
                .pipelines
                .combined
                .as_ref()
                .ok_or(RenderError::GraphPassMismatch)?;
            pass.set_pipeline(pipeline);
            pass.set_bind_group(2, ambient, &[]);
        } else {
            pass.set_pipeline(&self.pipelines.pipelines[stage as usize]);
        }
        pass.set_bind_group(0, &target.groups[stage as usize][read], &[]);
        if stage == Stage::Trace {
            pass.set_bind_group(1, structure.ok_or(RenderError::GraphPassMismatch)?, &[]);
        }
        let [x, y] = drawn.map(|axis| axis.div_ceil(TILE));
        pass.dispatch_workgroups(x, y, 1);
        Ok(())
    }
}
