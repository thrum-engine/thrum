//! Radius-bounded ambient visibility published after submission.
use crate::light_group as slots;
use crate::synthetic::forward::cache::HistoryLights;
use std::{collections::BTreeSet, sync::Arc};

use crate::synthetic::history_images::{HistoryImage, frame_parameters, sampled, view_entry};
use crate::synthetic::{recording::PassRecording, view::SyntheticView};
use crate::{
    binding,
    device::PipelineDevice,
    error::RenderError,
    graph::{Access, AccessKind, FrameGraph, PassBody, PassScope, PipelineKey, ResourceId},
    pass_key::{PassKey, PipelineRole},
    records::AmbientFrame,
    resources::quality::{QualityError, QualityInvalidation, QualityKnob, QualitySettings},
};

use super::program::AMBIENT_TILE as TILE;
const SAMPLES: HistoryImage = HistoryImage::new(0x414f, wgpu::TextureFormat::Rgba32Uint);
pub(in crate::synthetic) const RECEIVER_FORMAT: wgpu::TextureFormat =
    wgpu::TextureFormat::Rgba32Float;
pub(in crate::synthetic) const RECEIVER_ENTRY: &str = "ambient_receiver";
const VALUES: HistoryImage = HistoryImage::new(0x4150, wgpu::TextureFormat::Rg32Float);
const COMPUTE: wgpu::ShaderStages = wgpu::ShaderStages::COMPUTE;
const FRAGMENT: wgpu::ShaderStages = wgpu::ShaderStages::FRAGMENT;
const FLOAT: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: false };
const UINT: wgpu::TextureSampleType = wgpu::TextureSampleType::Uint;

const FRAME_BYTES: u64 = size_of::<AmbientFrame>() as u64;

pub(in crate::synthetic) use crate::pass_key::stages::AmbientStage as Stage;

impl Stage {
    const fn entry(self) -> &'static str {
        match self {
            Self::Trace => "trace_ambient",
            Self::Filter => "filter_ambient",
        }
    }
}

#[derive(Clone)]
pub(in crate::synthetic) struct Pipelines {
    stages: [crate::device::ComputePipeline; 2],
    inputs: [crate::device::PipelineInput<wgpu::BindGroupLayout>; 2],
    structure: wgpu::BindGroupLayout,
    depth: wgpu::BindGroupLayout,
}

struct Sample {
    target: Arc<()>,
    drawn: [u32; 2],
    #[cfg(feature = "creation-counters")]
    valid: bool,
}

pub(in crate::synthetic) struct Ambient {
    pipelines: Pipelines,
    settings: QualitySettings,
    radius: f32,
    submitted: Option<Sample>,
    pending: Option<Sample>,
    phase: u32,
}

#[derive(Clone)]
struct History {
    identity: Arc<()>,
    samples: [wgpu::TextureView; 2],
    filtered: [wgpu::TextureView; 2],
}

pub(in crate::synthetic) struct AmbientPasses {
    pub trace: Option<usize>,
    pub filter: usize,
    pub combined_accesses: Vec<Access>,
}

pub(in crate::synthetic) struct Target {
    history: History,
    uniform: wgpu::Buffer,
    depth: wgpu::BindGroup,
    groups: [[wgpu::BindGroup; 2]; 2],
    lights: HistoryLights,
}

impl Target {
    pub(in crate::synthetic) fn tally(&self, tally: &mut crate::memory::MemoryTally) {
        for view in self.history.samples.iter().chain(&self.history.filtered) {
            tally.texture("contact shading history", view.texture());
        }
    }
}

impl Pipelines {
    fn new(device: &PipelineDevice) -> Self {
        let uniform = binding::uniform(0, COMPUTE, FRAME_BYTES);
        let entries = [
            vec![
                uniform,
                sampled(2, COMPUTE, FLOAT),
                sampled(3, COMPUTE, UINT),
                SAMPLES.write(4),
                sampled(5, COMPUTE, FLOAT),
            ],
            vec![uniform, sampled(5, COMPUTE, UINT), VALUES.write(6)],
        ];
        let inputs = Stage::ALL.map(|stage| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(stage.name()),
                entries: &entries[stage as usize],
            })
        });
        let depth = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ambient receiver depth"),
            entries: &[sampled(1, COMPUTE, wgpu::TextureSampleType::Depth)],
        });
        let structure = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("traced ambient visibility structure"),
            entries: &[binding::acceleration_structure(15, COMPUTE)],
        });
        let shader = crate::features::programs::Shader::AmbientVisibility
            .compile(device, Stage::Trace.name());
        let stages = Stage::ALL.map(|stage| {
            let trace: [Option<&wgpu::BindGroupLayout>; 3] = [
                Some(&depth),
                Some(&structure),
                Some(&inputs[Stage::Trace as usize]),
            ];
            let filter: [Option<&wgpu::BindGroupLayout>; 1] =
                [Some(&inputs[Stage::Filter as usize])];
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(stage.name()),
                bind_group_layouts: match stage {
                    Stage::Trace => &trace,
                    Stage::Filter => &filter,
                },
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
        Self {
            stages,
            inputs,
            structure: structure.into_raw(),
            depth: depth.into_raw(),
        }
    }

    pub(super) fn trace_layout(&self) -> &wgpu::BindGroupLayout {
        &self.inputs[Stage::Trace as usize]
    }

    fn bind_inputs(
        &self,
        device: &wgpu::Device,
        uniform: &wgpu::Buffer,
        history: &History,
        motion: &wgpu::TextureView,
        receiver: &wgpu::TextureView,
    ) -> [[wgpu::BindGroup; 2]; 2] {
        Stage::ALL.map(|stage| {
            std::array::from_fn(|read| {
                let uniform = wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                };
                let write = 1 - read;
                let trace = [
                    uniform.clone(),
                    view_entry(2, motion),
                    view_entry(3, &history.samples[read]),
                    view_entry(4, &history.samples[write]),
                    view_entry(5, receiver),
                ];
                let filter = [
                    uniform,
                    view_entry(5, &history.samples[write]),
                    view_entry(6, &history.filtered[write]),
                ];
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(stage.name()),
                    layout: &self.inputs[stage as usize],
                    entries: match stage {
                        Stage::Trace => &trace,
                        Stage::Filter => &filter,
                    },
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
            label: Some("traced ambient visibility structure"),
            layout: &self.structure,
            entries: &[wgpu::BindGroupEntry {
                binding: 15,
                resource: tlas.as_binding(),
            }],
        })
    }
}

impl Ambient {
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

    pub(in crate::synthetic) fn commit_settings(&mut self) {
        if self.settings.commit() != QualityInvalidation::None {
            self.submitted = None;
        }
    }

    pub(in crate::synthetic) fn pipelines(&self) -> &Pipelines {
        &self.pipelines
    }

    pub(in crate::synthetic) fn for_camera(&self) -> Self {
        Self {
            pipelines: self.pipelines.clone(),
            settings: self.settings.clone(),
            submitted: None,
            pending: None,
            radius: self.radius,
            phase: 0,
        }
    }

    pub(in crate::synthetic) const EXTENT: &str = "Ambient occlusion extent";
    const SETTLE: &str = "Ambient occlusion settle length";

    pub(in crate::synthetic) fn new(device: &PipelineDevice, radius: f32) -> Self {
        let knob = |name: &str, effect, value, range, governor_steps| QualityKnob {
            name: name.into(),
            effect,
            value,
            range,
            invalidation: QualityInvalidation::EffectHistory,
            governor_steps,
        };
        let settings = QualitySettings::new(vec![
            knob(
                Self::EXTENT,
                "Trace no ambient rays, at half extent, or at full extent",
                1,
                0..=2,
                Some([1, 0, 0]),
            ),
            knob(
                Self::SETTLE,
                "Lifetime of an ambient ray sample in submitted frames",
                16,
                1..=31,
                None,
            ),
        ])
        .expect("valid ambient occlusion controls");
        Self {
            pipelines: Pipelines::new(device),
            settings,
            radius,
            submitted: None,
            pending: None,
            phase: 0,
        }
    }

    fn stride(&self) -> Option<u32> {
        match self.settings.knobs()[0].value {
            0 => None,
            1 => Some(2),
            _ => Some(1),
        }
    }

    pub(in crate::synthetic) fn light_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
        [
            binding::uniform(slots::AMBIENT_FRAME, FRAGMENT, FRAME_BYTES),
            sampled(slots::AMBIENT_HISTORY, FRAGMENT, FLOAT),
        ]
    }

    pub(in crate::synthetic) fn update(
        &mut self,
        queue: &wgpu::Queue,
        target: &Target,
        (view, previous): (&SyntheticView, &SyntheticView),
        drawn: [u32; 2],
        transform_valid: bool,
    ) {
        let stride = self.stride();
        let valid = stride.is_some()
            && transform_valid
            && self.submitted.as_ref().is_some_and(|old| {
                old.drawn == drawn && Arc::ptr_eq(&old.target, &target.history.identity)
            });
        let jitter = |view: &SyntheticView| {
            if view.raster_jitter_enabled() {
                view.raster_jitter_pixels()
            } else {
                [0.0; 2]
            }
        };
        let [jx, jy] = jitter(view);
        let [px, py] = jitter(previous);
        let camera = glam::Vec3::from_array(view.camera_position());
        let relative = (view.raster_projection() * glam::Mat4::from_translation(camera)).inverse();
        let frame = AmbientFrame {
            inverse: relative.to_cols_array_2d(),
            previous: previous.view_proj_columns(),
            camera: camera.extend(0.0).to_array(),
            extent: drawn,
            jitter_delta: [px - jx, py - jy],
            stride: stride.unwrap_or(0),
            valid: u32::from(valid),
            phase: self.phase,
            settle: self.settings.knobs()[1].value,
            radius: self.radius,
            quality: 0,
            hand: view.hand(),
            padding: 0,
            written_extent: drawn,
            current_jitter: [0.0; 2],
        };
        queue.write_buffer(&target.uniform, 0, bytemuck::bytes_of(&frame));
        self.pending = stride.map(|_| Sample {
            target: Arc::clone(&target.history.identity),
            drawn,
            #[cfg(feature = "creation-counters")]
            valid,
        });
    }

    pub(in crate::synthetic) fn submitted(&mut self) {
        self.submitted = self.pending.take();
        self.phase = self.phase.wrapping_add(1);
    }

    #[cfg(feature = "creation-counters")]
    pub(crate) fn last_valid(&self) -> bool {
        self.submitted.as_ref().is_some_and(|sample| sample.valid)
    }
}

impl Target {
    pub(in crate::synthetic) fn trace_group(&self, read: usize) -> &wgpu::BindGroup {
        &self.groups[Stage::Trace as usize][read]
    }

    pub(in crate::synthetic) fn light_inputs(
        &self,
        side: usize,
    ) -> (&wgpu::Buffer, &wgpu::TextureView) {
        (&self.uniform, &self.history.filtered[side])
    }
}

pub(in crate::synthetic) fn light_bindings<'a>(
    (uniform, visibility): (&'a wgpu::Buffer, &'a wgpu::TextureView),
) -> [wgpu::BindGroupEntry<'a>; 2] {
    [
        wgpu::BindGroupEntry {
            binding: slots::AMBIENT_FRAME,
            resource: uniform.as_entire_binding(),
        },
        view_entry(slots::AMBIENT_HISTORY, visibility),
    ]
}

impl Target {
    pub(in crate::synthetic) fn lights(&self) -> &HistoryLights {
        &self.lights
    }
}

impl Pipelines {
    pub(in crate::synthetic) fn target(
        &self,
        device: &wgpu::Device,
        depth: &wgpu::TextureView,
        motion: &wgpu::TextureView,
        receiver: &wgpu::TextureView,
        extent: [u32; 2],
    ) -> Target {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("traced ambient visibility frame"),
            size: FRAME_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let history = History {
            identity: Arc::new(()),
            samples: SAMPLES.views(device, "submitted ambient ray samples", extent),
            filtered: VALUES.views(device, "submitted ambient visibility", extent),
        };
        let groups = self.bind_inputs(device, &uniform, &history, motion, receiver);
        let depth = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ambient receiver depth"),
            layout: &self.depth,
            entries: &[view_entry(1, depth)],
        });
        Target {
            history,
            uniform,
            depth,
            groups,
            lights: HistoryLights::new(),
        }
    }
}

pub(in crate::synthetic) fn append(
    key: PipelineKey,
    combined: bool,
    graph: &mut FrameGraph,
    keys: &mut BTreeSet<PipelineKey>,
    forward: &mut Vec<Access>,
    extent: [u32; 2],
    [depth, motion, receiver]: [&ResourceId; 3],
    structure: Option<&ResourceId>,
) -> Result<AmbientPasses, RenderError> {
    let structure = structure.ok_or(RenderError::GraphPassMismatch)?;
    let [previous_samples, samples] = SAMPLES.declare(graph, key.device_generation, extent)?;
    let [previous_values, values] = VALUES.declare(graph, key.device_generation, extent)?;
    let params = frame_parameters(graph, FRAME_BYTES)?;
    let read = |resource: &ResourceId| Access::new(resource.clone(), 0..1, AccessKind::SampledRead);
    let write =
        |resource: &ResourceId| Access::new(resource.clone(), 0..1, AccessKind::StorageWrite);
    forward.extend([params.clone(), read(&previous_values)]);
    let trace_accesses = vec![
        params.clone(),
        read(motion),
        read(receiver),
        read(&previous_samples),
        write(&samples),
    ];
    let mut declare = |stage, accesses| {
        let key = PipelineRole::Ambient(stage as u32).key(key);
        keys.insert(key);
        graph.declare(
            PassKey::Ambient(stage),
            PassBody {
                scope: PassScope::View(1),
                pipeline: Some(key),
                accesses,
                external_side_effect: true,
            },
        )
    };
    let (trace, combined_accesses) = if combined {
        (None, trace_accesses)
    } else {
        let mut accesses = trace_accesses;
        accesses.extend([
            read(depth),
            Access::new(structure.clone(), 0..1, AccessKind::RayQuery),
        ]);
        (Some(declare(Stage::Trace, accesses)), Vec::new())
    };
    let filter = declare(Stage::Filter, vec![params, read(&samples), write(&values)]);
    Ok(AmbientPasses {
        trace,
        filter,
        combined_accesses,
    })
}

impl Target {
    #[cfg(feature = "creation-counters")]
    pub(in crate::synthetic) fn samples(&self, side: usize) -> &wgpu::Texture {
        self.history.samples[side].texture()
    }

    pub(in crate::synthetic) fn share_history(
        &mut self,
        first: &Self,
        device: &wgpu::Device,
        pipelines: &Pipelines,
        motion: &wgpu::TextureView,
        receiver: &wgpu::TextureView,
    ) {
        self.history.clone_from(&first.history);
        // Lighting and compute both sampled the old image pair.
        self.lights.invalidate();
        self.groups = pipelines.bind_inputs(device, &self.uniform, &self.history, motion, receiver);
    }
}

impl Ambient {
    pub(in crate::synthetic) fn enabled(&self) -> bool {
        self.stride().is_some()
    }

    pub(in crate::synthetic) fn encode(
        &self,
        target: &Target,
        stage: Stage,
        read: usize,
        drawn: [u32; 2],
        structure: Option<&wgpu::BindGroup>,
        recording: PassRecording<'_>,
    ) -> Result<(), RenderError> {
        let stride = self.stride().ok_or(RenderError::GraphPassMismatch)?;
        let mut pass = recording.compute()?;
        pass.set_pipeline(&self.pipelines.stages[stage as usize]);
        match stage {
            Stage::Trace => {
                let structure = structure.ok_or(RenderError::GraphPassMismatch)?;
                pass.set_bind_group(0, &target.depth, &[]);
                pass.set_bind_group(1, structure, &[]);
                pass.set_bind_group(2, target.trace_group(read), &[]);
            }
            Stage::Filter => {
                pass.set_bind_group(0, &target.groups[stage as usize][read], &[]);
            }
        }
        let [x, y] = drawn.map(|axis| axis.div_ceil(stride * TILE));
        pass.dispatch_workgroups(x, y, 1);
        Ok(())
    }
}
