//! Light that has bounced, held by probes round the camera.
//!
//! Nested grids of probes follow the camera ([`math`]). A picture takes one step, which updates one
//! in eight of them, and some out of their turn where the light changes: it asks for their rays, blends the
//! light those find into what the probes hold and moves probes out of solids. The picture's own surfaces are
//! lit by it: after them it would cost less, but a door that opens would light its room a picture late. Where
//! no light from before can be right a fill takes the step's place, so that the first picture of a room is
//! lit. What traces the rays, the device's hardware or a shader, is the affair of `RayBatch`.

use std::collections::BTreeSet;
use std::mem::offset_of;

use glam::{Vec2, Vec3};

use crate::atmosphere::EnvironmentProducts;
use crate::binding;
use crate::device::PipelineDevice;
use crate::features::programs::Shader;
use crate::graph::{
    Access, AccessKind, FrameGraph, PassBody, PassScope, PipelineKey, ResourceDescriptor,
    ResourceId, ResourceScope,
};
use crate::pass_key::{PassKey, PipelineRole};
use crate::resources::quality::{QualityInvalidation, QualityKnob, QualitySettings};
use crate::synthetic::raytrace::{
    HitRadianceProducts,
    batch::{RayBatch, RayBatchConfig, RayBatchRequest, RayBatchResult},
};
use crate::{error::RenderError, synthetic::recording::PassRecording};

pub(crate) mod math;
pub(crate) mod program;
pub(crate) use math::{
    ATLAS_HEIGHT, ATLAS_WIDTH, CASCADE_COUNT_U32, DISTANCE_INTERIOR, IRRADIANCE_INTERIOR,
    MAX_STEPS, PROBES_PER_STEP, ProbeState, ProbeVolumeConfig, ProbeVolumeRecord, RAYS_PER_PROBE,
    RAYS_PER_STEP, TOTAL_PROBES, VolumeSchedule,
};
use program::{FORWARD_SLOTS, hit_indirect_wgsl};

/// Bytes from one step's configuration to the next: every device can bind a uniform there.
const CONFIG_STRIDE: usize = 256;

use crate::pass_key::stages::{BLEND_PASS, GENERATE_PASS, ProbeVolumeStage as Stage, WRITE_PASS};
/// Where the probes' places are in the volume's record.
const PLACES_AT: u64 = offset_of!(ProbeVolumeRecord, places) as u64;
const ATLAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const ATLAS_USAGE: wgpu::TextureUsages =
    wgpu::TextureUsages::TEXTURE_BINDING.union(wgpu::TextureUsages::STORAGE_BINDING);
/// Bytes of the rays that a step asks for, of what they find, and of the light and the distances
/// that wait for the atlas.
const REQUEST_BYTES: u64 = RAYS_PER_STEP as u64 * size_of::<RayBatchRequest>() as u64;
const RESULT_BYTES: u64 = RAYS_PER_STEP as u64 * size_of::<RayBatchResult>() as u64;
const STAGED_LIGHT_BYTES: u64 =
    PROBES_PER_STEP as u64 * (IRRADIANCE_INTERIOR * IRRADIANCE_INTERIOR) as u64 * 16;
const STAGED_DISTANCE_BYTES: u64 =
    PROBES_PER_STEP as u64 * (DISTANCE_INTERIOR * DISTANCE_INTERIOR) as u64 * 4;

/// What a reader of the volume binds: one storage buffer, one image and a sampler.
fn reader_layout(
    [volume, atlas, sampler]: [u32; 3],
    stage: wgpu::ShaderStages,
) -> [wgpu::BindGroupLayoutEntry; 3] {
    [
        binding::storage(volume, stage, true, size_of::<ProbeVolumeRecord>() as u64),
        atlas_layout(atlas, stage),
        binding::sampler(sampler, stage, wgpu::SamplerBindingType::Filtering),
    ]
}

fn atlas_layout(at: u32, stage: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    binding::texture(
        at,
        stage,
        wgpu::TextureSampleType::Float { filterable: true },
        wgpu::TextureViewDimension::D2Array,
    )
}

/// Layout entries for the probe volume in the forward light group.
pub(in crate::synthetic) fn forward_layout_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
    // A late draw asks once for each particle, in its vertex stage.
    reader_layout(FORWARD_SLOTS, wgpu::ShaderStages::VERTEX_FRAGMENT)
}

impl ProbeVolume {
    /// The volume's bindings in the forward light group.
    pub(in crate::synthetic) fn forward_light_bindings(&self) -> [wgpu::BindGroupEntry<'_>; 3] {
        reader_entries(
            FORWARD_SLOTS,
            &self.volume_buffer,
            &self.atlas,
            &self.sampler,
        )
    }
}

fn reader_entries<'a>(
    slots: [u32; 3],
    volume: &'a wgpu::Buffer,
    atlas: &'a wgpu::TextureView,
    sampler: &'a wgpu::Sampler,
) -> [wgpu::BindGroupEntry<'a>; 3] {
    let bound = [
        volume.as_entire_binding(),
        wgpu::BindingResource::TextureView(atlas),
        wgpu::BindingResource::Sampler(sampler),
    ];
    std::array::from_fn(|at| wgpu::BindGroupEntry {
        binding: slots[at],
        resource: bound[at].clone(),
    })
}

/// Ray work lasts from generation through writing one step, inside a
/// single ordered dispatch sequence. It carries no accepted light.
#[derive(Clone)]
struct StepBuffers {
    requests: wgpu::Buffer,
    results: wgpu::Buffer,
    staged_light: wgpu::Buffer,
    staged_distance: wgpu::Buffer,
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Scene(&'a wgpu::Queue, &'a HitRadianceProducts),
    Observer(&'a ProbeVolume),
}

/// GPU resources and compute pipelines for the cascaded probe volume.
pub(in crate::synthetic) struct ProbeVolume {
    /// How many probes a picture updates, which gives way when a frame is late.
    pub(in crate::synthetic) settings: QualitySettings,
    schedule: VolumeSchedule,
    /// The probes that each step of the pending picture updates, how many of them are out of their turn,
    /// and the rays for each.
    steps: Vec<[u32; 3]>,
    /// Whether those steps fill the volume for this very picture.
    fills: bool,
    config_buffer: wgpu::Buffer,
    step_buffers: StepBuffers,
    /// A [`ProbeVolumeRecord`].
    volume_buffer: wgpu::Buffer,
    atlas: wgpu::TextureView,
    sampler: wgpu::Sampler,
    enter: ComputeStep,
    choose: ComputeStep,
    generate: ComputeStep,
    ray_batch: RayBatch,
    ray_batch_group: wgpu::BindGroup,
    read_group: wgpu::BindGroup,
    blend: ComputeStep,
    write: ComputeStep,
    memory_bytes: u64,
}

/// One of a step's own passes. Its first binding is the step's configuration.
struct ComputeStep {
    pipeline: crate::device::ComputePipeline,
    group: wgpu::BindGroup,
}

impl ComputeStep {
    /// `bound` is what the shader binds after the configuration, in order.
    fn new(
        device: &PipelineDevice,
        pass: &'static str,
        (shader, entry_point): (Shader, &'static str),
        config: &wgpu::Buffer,
        bound: Vec<(wgpu::BindGroupLayoutEntry, wgpu::BindingResource<'_>)>,
        reuse: Option<&Self>,
    ) -> Self {
        let (mut layout, mut resources) = (vec![step_config_layout()], vec![step_config(config)]);
        for (entry, resource) in bound {
            layout.push(entry);
            resources.push(resource);
        }
        for (entry, at) in layout.iter_mut().zip(0..) {
            entry.binding = at;
        }
        let (layout, pipeline) = if let Some(step) = reuse {
            (
                step.pipeline.get_bind_group_layout(0),
                step.pipeline.clone(),
            )
        } else {
            // The pipeline layout needs the binding descriptor to identify a reusable step.
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(pass),
                entries: &layout,
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(pass),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.compute(&wgpu::ComputePipelineDescriptor {
                label: Some(pass),
                layout: Some(&pipeline_layout),
                module: &shader.compile(device, pass),
                entry_point: Some(entry_point),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });
            (layout.into_raw(), pipeline)
        };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(pass),
            layout: &layout,
            entries: &resources
                .into_iter()
                .zip(0..)
                .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource })
                .collect::<Vec<_>>(),
        });
        Self { pipeline, group }
    }

    fn dispatch(&self, pass: &mut wgpu::ComputePass<'_>, step: u32, groups: u32) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[step]);
        pass.dispatch_workgroups(groups, 1, 1);
    }
}

impl ProbeVolume {
    pub(in crate::synthetic) fn new(
        device: &PipelineDevice,
        queue: &wgpu::Queue,
        environment: EnvironmentProducts,
        hit_radiance: &HitRadianceProducts,
    ) -> Self {
        Self::prepare(device, environment, Source::Scene(queue, hit_radiance))
    }

    pub(super) fn for_observer(
        &self,
        device: &PipelineDevice,
        environment: EnvironmentProducts,
    ) -> Self {
        Self::prepare(device, environment, Source::Observer(self))
    }

    fn prepare(
        device: &PipelineDevice,
        environment: EnvironmentProducts,
        source: Source<'_>,
    ) -> Self {
        let parent = match source {
            Source::Observer(scene) => Some(scene),
            Source::Scene(..) => None,
        };
        let settings = QualitySettings::new(vec![QualityKnob {
            name: "light probe updates".into(),
            effect: "Probes of bounced light updated for each picture; with fewer it follows a change later",
            value: math::UPDATES[0],
            range: math::UPDATES[2]..=math::UPDATES[0],
            invalidation: QualityInvalidation::None,
            governor_steps: Some(math::UPDATES),
        }])
        .expect("valid light probe control");
        let vis = wgpu::ShaderStages::COMPUTE;
        let mut memory_bytes = 0;
        let mut buffer = |label, size, usage| {
            memory_bytes += size;
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let uniform = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let storage = wgpu::BufferUsages::STORAGE;
        let config_buffer = buffer(
            "probe volume config",
            CONFIG_STRIDE as u64 * u64::from(MAX_STEPS),
            uniform,
        );
        let volume_buffer = buffer(
            "probe volume",
            size_of::<ProbeVolumeRecord>() as u64,
            storage | wgpu::BufferUsages::COPY_DST,
        );
        let states = buffer(
            "probe states",
            size_of::<ProbeState>() as u64 * u64::from(TOTAL_PROBES),
            storage,
        );
        let work = if let Some(scene) = parent {
            scene.step_buffers.clone()
        } else {
            StepBuffers {
                requests: buffer("probe ray requests", REQUEST_BYTES, storage),
                results: buffer("probe ray results", RESULT_BYTES, storage),
                staged_light: buffer("probe staged irradiance", STAGED_LIGHT_BYTES, storage),
                staged_distance: buffer("probe staged distance", STAGED_DISTANCE_BYTES, storage),
            }
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("probe atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_WIDTH,
                height: ATLAS_HEIGHT,
                depth_or_array_layers: CASCADE_COUNT_U32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ATLAS_FORMAT,
            usage: ATLAS_USAGE,
            view_formats: &[],
        });
        let atlas = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("probe atlas"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("probe atlas sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        // What the rays read of the volume at the points they hit.
        let read_layout = device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("probe volume read layout"),
                entries: &reader_layout([0, 1, 2], vis),
            })
            .into_raw();
        let read_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("probe volume read bindings"),
            layout: &read_layout,
            entries: &reader_entries([0, 1, 2], &volume_buffer, &atlas, &sampler),
        });
        let (ray_batch, ray_batch_group) = match source {
            Source::Observer(scene) => (
                scene.ray_batch.for_observer(environment),
                scene.ray_batch_group.clone(),
            ),
            Source::Scene(queue, hit_radiance) => {
                let batch_config = buffer(
                    "probe ray batch config",
                    size_of::<RayBatchConfig>() as u64,
                    uniform,
                );
                let rays = RayBatchConfig {
                    ray_count: RAYS_PER_STEP,
                    ..Default::default()
                };
                queue.write_buffer(&batch_config, 0, bytemuck::bytes_of(&rays));
                let batch = RayBatch::new(
                    device,
                    environment,
                    hit_radiance,
                    &read_layout,
                    &hit_indirect_wgsl(3),
                );
                let group =
                    batch.create_batch_group(device, &batch_config, &work.requests, &work.results);
                (batch, group)
            }
        };
        memory_bytes += crate::memory::texture_bytes(&texture);

        let [enter, choose, generate, blend, write] = Self::bind_steps(
            device,
            &config_buffer,
            &states,
            &volume_buffer,
            &atlas,
            &sampler,
            &work,
            parent,
        );
        Self {
            settings,
            step_buffers: work,
            schedule: VolumeSchedule::new(),
            steps: Vec::new(),
            fills: false,
            config_buffer,
            volume_buffer,
            atlas,
            sampler,
            enter,
            choose,
            generate,
            ray_batch,
            ray_batch_group,
            read_group,
            blend,
            write,
            memory_bytes,
        }
    }

    fn bind_steps(
        device: &PipelineDevice,
        config_buffer: &wgpu::Buffer,
        states: &wgpu::Buffer,
        volume_buffer: &wgpu::Buffer,
        atlas: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        work: &StepBuffers,
        parent: Option<&Self>,
    ) -> [ComputeStep; 5] {
        let vis = wgpu::ShaderStages::COMPUTE;
        let StepBuffers {
            requests,
            results,
            staged_light,
            staged_distance,
        } = work;
        let places = || {
            wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: volume_buffer,
                offset: PLACES_AT,
                size: None,
            })
        };
        // An entry's place is its place in the list.
        let held = |read_only, least: usize| binding::storage(0, vis, read_only, least as u64);
        let image = || wgpu::BindingResource::TextureView(atlas);
        let programs = parent.map(|p| [&p.enter, &p.choose, &p.generate]);
        let [enter, choose, generate] =
            [("enter", 0), ("choose", 1), ("main", 2)].map(|(entry_point, index)| {
                ComputeStep::new(
                    device,
                    GENERATE_PASS,
                    (Shader::ProbeVolumeGenerate, entry_point),
                    config_buffer,
                    vec![
                        (
                            held(false, size_of::<ProbeState>()),
                            states.as_entire_binding(),
                        ),
                        (
                            held(false, size_of::<ProbeVolumeRecord>()),
                            volume_buffer.as_entire_binding(),
                        ),
                        (
                            held(false, size_of::<RayBatchRequest>()),
                            requests.as_entire_binding(),
                        ),
                    ],
                    programs.map(|steps| steps[index]),
                )
            });
        let blend = ComputeStep::new(
            device,
            BLEND_PASS,
            (Shader::ProbeVolumeBlend, "main"),
            config_buffer,
            vec![
                (
                    held(false, size_of::<ProbeState>()),
                    states.as_entire_binding(),
                ),
                (held(false, 4), places()),
                (
                    held(true, size_of::<RayBatchRequest>()),
                    requests.as_entire_binding(),
                ),
                (
                    held(true, size_of::<RayBatchResult>()),
                    results.as_entire_binding(),
                ),
                (atlas_layout(0, vis), image()),
                (
                    binding::sampler(0, vis, wgpu::SamplerBindingType::Filtering),
                    wgpu::BindingResource::Sampler(sampler),
                ),
                (held(false, 16), staged_light.as_entire_binding()),
                (held(false, 4), staged_distance.as_entire_binding()),
            ],
            parent.map(|p| &p.blend),
        );
        let write = ComputeStep::new(
            device,
            WRITE_PASS,
            (Shader::ProbeVolumeWrite, "main"),
            config_buffer,
            vec![
                (held(true, 16), staged_light.as_entire_binding()),
                (held(true, 4), staged_distance.as_entire_binding()),
                (
                    binding::storage_texture(
                        0,
                        vis,
                        wgpu::StorageTextureAccess::WriteOnly,
                        ATLAS_FORMAT,
                        wgpu::TextureViewDimension::D2Array,
                    ),
                    image(),
                ),
            ],
            parent.map(|p| &p.write),
        );
        [enter, choose, generate, blend, write]
    }

    pub(in crate::synthetic) fn memory_bytes(&self) -> u64 {
        self.memory_bytes
    }

    pub(super) fn settled(&self) -> bool {
        self.schedule.settled()
    }
    pub(super) fn held(&self) -> bool {
        self.schedule.held()
    }
    /// The first eye to submit a cold cluster must fill its own light,
    /// even if the usual driver prepared a picture and then lost it.
    pub(super) fn must_produce(&self, driver: bool) -> bool {
        driver || !self.held()
    }
    pub(super) fn sees(&self, exposure: &wgpu::Buffer) -> bool {
        self.ray_batch.sees(exposure)
    }
    pub(super) fn use_sky(&mut self, sky: EnvironmentProducts) {
        self.ray_batch.use_sky(sky);
    }
    pub(super) fn exchange_sky(&mut self, sky: &mut EnvironmentProducts) {
        self.ray_batch.exchange_sky(sky);
    }
    pub(super) fn did_work(&self) -> bool {
        !self.steps.is_empty()
    }
    pub(super) fn record(&self) -> &wgpu::Buffer {
        &self.volume_buffer
    }

    fn read_only(&mut self) {
        self.schedule.discard();
        self.steps.clear();
    }

    /// A peer has already scrolled and lit this cluster. Skip every
    /// producer and change only the eye used to read its atlas.
    pub(super) fn borrow(&mut self, queue: &wgpu::Queue, eye: Vec3) {
        self.read_only();
        queue.write_buffer(
            &self.volume_buffer,
            offset_of!(ProbeVolumeRecord, eye) as u64,
            bytemuck::bytes_of(&eye.extend(0.).to_array()),
        );
    }

    /// The rays of a picture that fills nothing.
    pub(in crate::synthetic) fn rays_per_frame(&self) -> u32 {
        math::updates(self.settings.knobs()[0].value) * RAYS_PER_PROBE
    }

    /// Prepare the pending picture's steps without committing state until `submitted()`. `sky` is the
    /// way to the Sun, the light it gives and which sky the overlay draws.
    pub(in crate::synthetic) fn update(
        &mut self,
        queue: &wgpu::Queue,
        camera: Vec3,
        cut: bool,
        sky: (Vec3, Vec3, Vec2),
    ) {
        self.update_cluster(
            queue,
            camera,
            camera,
            cut,
            sky,
            self.settings.knobs()[0].value,
        );
    }
    pub(super) fn update_cluster(
        &mut self,
        queue: &wgpu::Queue,
        camera: Vec3,
        center: Vec3,
        cut: bool,
        sky: (Vec3, Vec3, Vec2),
        updates: u32,
    ) {
        let configs = self.schedule.prepare(center, cut, sky, updates);
        let mut slots = vec![[0_u8; CONFIG_STRIDE]; configs.len()];
        for (slot, config) in slots.iter_mut().zip(&configs) {
            slot[..size_of::<ProbeVolumeConfig>()].copy_from_slice(bytemuck::bytes_of(config));
        }
        queue.write_buffer(&self.config_buffer, 0, slots.as_flattened());
        queue.write_buffer(
            &self.volume_buffer,
            offset_of!(ProbeVolumeRecord, eye) as u64,
            bytemuck::bytes_of(&camera.extend(0.0).to_array()),
        );
        self.fills = configs[0].filling == 1;
        self.steps.clear();
        self.steps.extend(
            configs
                .iter()
                .map(|step| [step.probes(), step.hurried(), step.rays]),
        );
    }

    /// Take none of the steps that `update` prepared, for a capture that is never committed: it reads
    /// the light as the last picture left it. Where the probes hold none, or another place's, the
    /// capture fills them for itself and the next picture fills them again.
    pub(in crate::synthetic) fn hold(&mut self, cut: bool) {
        if self.schedule.held() && !cut {
            self.read_only();
        } else {
            self.schedule.invalidate();
        }
    }

    /// Commit the pending frame update after GPU submission succeeds.
    pub(in crate::synthetic) fn submitted(&mut self) {
        self.schedule.submitted();
    }

    /// Invalidate probe history (e.g. on timeline/epoch reset).
    pub(in crate::synthetic) fn invalidate(&mut self) {
        self.schedule.invalidate();
    }

    /// Declare the volume, what fills it and the picture's own step, before the surfaces that read it.
    pub(super) fn append_graph(
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        base: PipelineKey,
        scene: Access,
        forward_accesses: &mut Vec<Access>,
    ) -> Result<(), RenderError> {
        let volume = Self::volume_resource(graph, base, 0x5056_0001)?;
        let before = Self::atlas_resource(graph, base, 0x5056_0002)?;
        let atlas = Self::atlas_resource(graph, base, 0x5056_0003)?;
        // All four stages for each step.
        Self::declare(
            graph,
            keys,
            base,
            Stage::Fill,
            vec![
                scene.clone(),
                Access::new(volume, 0..1, AccessKind::StorageWrite),
                Access::new(before, 0..1, AccessKind::SampledRead),
                Access::new(atlas.clone(), 0..1, AccessKind::StorageWrite),
            ],
        );
        let mut buffer = |bytes| {
            let usage = wgpu::BufferUsages::STORAGE;
            graph.resource(
                ResourceDescriptor::Buffer { bytes, usage },
                ResourceScope::Transient,
            )
        };
        let requests = buffer(REQUEST_BYTES)?;
        let results = buffer(RESULT_BYTES)?;
        let staged_light = buffer(STAGED_LIGHT_BYTES)?;
        let staged_distance = buffer(STAGED_DISTANCE_BYTES)?;
        let stepped = Self::atlas_resource(graph, base, 0x5056_0004)?;
        let volume = Self::volume_resource(graph, base, 0x5056_0005)?;
        let access = |resource: &ResourceId, kind| Access::new(resource.clone(), 0..1, kind);
        let (reads, writes) = (AccessKind::StorageRead, AccessKind::StorageWrite);
        Self::declare(
            graph,
            keys,
            base,
            Stage::Generate,
            vec![access(&requests, writes)],
        );
        // A ray's hit is lit by what the probes held before.
        Self::declare(
            graph,
            keys,
            base,
            Stage::Trace,
            vec![
                scene,
                access(&requests, reads),
                access(&atlas, AccessKind::SampledRead),
                access(&results, writes),
            ],
        );
        Self::declare(
            graph,
            keys,
            base,
            Stage::Blend,
            vec![
                access(&requests, reads),
                access(&results, reads),
                access(&atlas, AccessKind::SampledRead),
                access(&volume, writes),
                access(&staged_light, writes),
                access(&staged_distance, writes),
            ],
        );
        Self::declare(
            graph,
            keys,
            base,
            Stage::Write,
            vec![
                access(&staged_light, reads),
                access(&staged_distance, reads),
                access(&stepped, writes),
            ],
        );
        forward_accesses.push(access(&volume, reads));
        forward_accesses.push(access(&stepped, AccessKind::SampledRead));
        Ok(())
    }

    fn persistent(base: PipelineKey, owner: u32) -> ResourceScope {
        ResourceScope::History {
            owner: owner.into(),
            epoch: base.device_generation,
            initialized: true,
        }
    }

    /// Where the grids and the probes are, after a fill or after the picture's own step.
    fn volume_resource(
        graph: &mut FrameGraph,
        base: PipelineKey,
        owner: u32,
    ) -> Result<ResourceId, RenderError> {
        Ok(graph.resource(
            ResourceDescriptor::Buffer {
                bytes: size_of::<ProbeVolumeRecord>() as u64,
                usage: wgpu::BufferUsages::STORAGE,
            },
            Self::persistent(base, owner),
        )?)
    }

    /// The atlas as the last picture left it, after a fill, or after the picture's own step.
    fn atlas_resource(
        graph: &mut FrameGraph,
        base: PipelineKey,
        owner: u32,
    ) -> Result<ResourceId, RenderError> {
        Ok(graph.resource(
            ResourceDescriptor::Texture {
                dimension: crate::graph::TextureKind::D2,
                width: ATLAS_WIDTH,
                height: ATLAS_HEIGHT,
                layers: CASCADE_COUNT_U32,
                mips: 1,
                samples: 1,
                format: ATLAS_FORMAT,
                usage: ATLAS_USAGE,
            },
            Self::persistent(base, owner),
        )?)
    }

    fn declare(
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        base: PipelineKey,
        stage: Stage,
        accesses: Vec<Access>,
    ) {
        let key = PipelineRole::ProbeVolume(stage.slot()).key(base);
        keys.insert(key);
        graph.declare(
            PassKey::ProbeVolume(stage),
            PassBody {
                scope: PassScope::View(1),
                pipeline: Some(key),
                accesses,
                external_side_effect: true,
            },
        );
    }

    /// A fill and a picture's own step are exclusive. An empty pass would
    /// reserve timestamps that Metal never writes.
    pub(super) fn work(&self, stage: Stage) -> Option<ProbeWork<'_>> {
        ((stage == Stage::Fill) == self.fills && self.did_work()).then_some(ProbeWork {
            volume: self,
            stage,
        })
    }
}

/// A nonempty pass over this frame's published probe schedule.
pub(super) struct ProbeWork<'a> {
    volume: &'a ProbeVolume,
    stage: Stage,
}

impl ProbeWork<'_> {
    fn stages(&self) -> &[Stage] {
        if self.stage == Stage::Fill {
            &[Stage::Generate, Stage::Trace, Stage::Blend, Stage::Write]
        } else {
            std::slice::from_ref(&self.stage)
        }
    }

    pub(super) fn traces(&self) -> bool {
        self.stages().contains(&Stage::Trace)
    }

    pub(super) fn encode(
        self,
        exposure: usize,
        hits: Option<&wgpu::BindGroup>,
        recording: PassRecording<'_>,
    ) -> Result<(), RenderError> {
        let volume = self.volume;
        let stages = self.stages();
        let scene = hits
            .map(|group| volume.ray_batch.scene_groups(exposure, group))
            .transpose()?;
        let mut pass = recording.compute()?;
        let offsets = (0_u32..).step_by(CONFIG_STRIDE);
        for (step, (offset, &[probes, hurried, rays])) in offsets.zip(&volume.steps).enumerate() {
            for stage in stages {
                match (stage, scene) {
                    (Stage::Generate, _) => {
                        // Cells enter once. All steps of a fill and its readers know the volume is new.
                        if step == 0 {
                            (volume.enter).dispatch(&mut pass, offset, TOTAL_PROBES.div_ceil(64));
                        }
                        if hurried > 0 {
                            volume.choose.dispatch(&mut pass, offset, hurried);
                        }
                        (volume.generate).dispatch(&mut pass, offset, probes.div_ceil(64));
                    }
                    (Stage::Trace, Some(scene)) => volume.ray_batch.dispatch(
                        &mut pass,
                        scene,
                        &volume.ray_batch_group,
                        &volume.read_group,
                        probes * rays,
                    ),
                    (Stage::Blend, _) => volume.blend.dispatch(&mut pass, offset, probes),
                    (Stage::Write, _) => volume.write.dispatch(&mut pass, offset, probes),
                    (Stage::Trace | Stage::Fill, _) => return Err(RenderError::GraphPassMismatch),
                }
            }
        }
        Ok(())
    }
}

/// One step's configuration, which a compute pass finds at the step's own offset.
fn step_config(buffer: &wgpu::Buffer) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: 0,
        size: wgpu::BufferSize::new(size_of::<ProbeVolumeConfig>() as u64),
    })
}

fn step_config_layout() -> wgpu::BindGroupLayoutEntry {
    let mut entry = binding::uniform(
        0,
        wgpu::ShaderStages::COMPUTE,
        size_of::<ProbeVolumeConfig>() as u64,
    );
    if let wgpu::BindingType::Buffer {
        has_dynamic_offset, ..
    } = &mut entry.ty
    {
        *has_dynamic_offset = true;
    }
    entry
}

#[cfg(test)]
mod tests {
    use super::program::{Readers, read_wgsl};
    use super::*;
    use crate::shaders::wgsl;

    #[test]
    fn a_step_and_a_reader_need_nothing_that_a_browser_lacks() {
        for source in [
            Shader::ProbeVolumeGenerate.source(),
            Shader::ProbeVolumeBlend.source(),
            Shader::ProbeVolumeWrite.source(),
            read_wgsl(1, FORWARD_SLOTS, Readers::Alone).into(),
            [
                wgsl!("synthetic/forward/quad.wgsl"),
                &read_wgsl(1, FORWARD_SLOTS, Readers::Quad),
            ]
            .concat()
            .into(),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
        }
    }
}
