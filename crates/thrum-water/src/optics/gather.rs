//! Build and dispatch the gather for the admitted regions of the current view.
use super::{
    BODY_CAPACITY, BodyBounds, GatherTap, Inputs, MirrorRoughness, Optics, OpticsBodies,
    OpticsPaths, PASS, SOURCE, UNDER, declaration, entry, quality, regions, uniform,
};
use bytemuck::Zeroable;
use thrum_render::{
    atmosphere::EnvironmentProducts,
    binding,
    contribution::{ContributionFrame, QualitySettings, SceneSurface},
};
use thrum_water_model::Map;

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent per-frame admissions of the gather, set from different sources"
)]
pub(crate) struct Gather {
    profile: Optics,
    pub(crate) buffer: wgpu::Buffer,
    pub(crate) witness: Option<wgpu::Buffer>,
    group: wgpu::BindGroup,
    pipeline: thrum_render::runtime::ComputePipeline,
    fields: regions::Shallows,
    dispatch: [u32; 2],
    pub(crate) surface: bool,
    pub(crate) underwater: bool,
    pub(crate) under: bool,
    /// The profile asks for a scene mirror and the quality selection draws none, so the
    /// screen trace stands in for it on rippled water.
    pub(crate) mirror_stand_in: bool,
}

impl Gather {
    pub(crate) fn paths(&self) -> OpticsPaths {
        self.profile.paths
    }

    pub(crate) fn new(
        surface: &SceneSurface<'_>,
        environment: &EnvironmentProducts,
        profile: Optics,
        library: &str,
        underwater: bool,
        (surface_optics, falls): (bool, bool),
        tap: Option<&GatherTap>,
    ) -> Self {
        let device = surface.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water gather regions"),
            size: size_of::<Inputs>() as u64,
            usage: wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let witness = tap
            .filter(|_| falls)
            .and_then(|_| GatherTap::allocate(surface));
        let mut entries = vec![uniform(wgpu::ShaderStages::COMPUTE)];
        let mut bindings = vec![entry(&buffer)];
        if let Some(witness) = &witness {
            entries.push(binding::storage(15, wgpu::ShaderStages::COMPUTE, false, 0));
            bindings.push(wgpu::BindGroupEntry {
                binding: 15,
                resource: witness.as_entire_binding(),
            });
        }
        let regions = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water gather regions"),
            entries: &entries,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water gather regions"),
            layout: &regions,
            entries: &bindings,
        });
        let inputs = declaration().input_layout(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(PASS),
            bind_group_layouts: &[
                Some(surface.view_layout),
                Some(&inputs),
                Some(&environment.layout),
                Some(&regions),
            ],
            immediate_size: 0,
        });
        let mut source = library.to_owned()
            + crate::VIEW_RECORDS
            + include_str!("regions.wgsl")
            + include_str!("gather.wgsl");
        let entry_point = if falls {
            source.push_str(include_str!("../falls/gather.wgsl"));
            "gather_falls"
        } else {
            "gather"
        };
        source.push_str(if falls && witness.is_some() {
            include_str!("../falls/gather_witness.wgsl")
        } else {
            "fn record_fall_gather(_pixel: vec2<u32>, _colour: vec4<f32>, _depth: f32) {}"
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(PASS),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.compute(&wgpu::ComputePipelineDescriptor {
            label: Some(PASS),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some(entry_point),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        Self {
            profile,
            buffer,
            witness,
            group,
            pipeline,
            fields: regions::Shallows::default(),
            dispatch: [0; 2],
            underwater,
            surface: surface_optics,
            under: false,
            mirror_stand_in: false,
        }
    }

    pub(crate) fn record(
        &mut self,
        queue: &wgpu::Queue,
        frame: &ContributionFrame,
        map: Option<&Map>,
        (opaque, falls): (&OpticsBodies, &[BodyBounds]),
        water_level: f64,
        displacement: [f32; 2],
        roughness: MirrorRoughness,
        underwater_admitted: bool,
        film: Option<BodyBounds>,
        shaft_extent: [u32; 2],
        quality: Option<&QualitySettings>,
    ) {
        let published = opaque.0.lock().expect("water optics bodies");
        let boxes = &published.boxes;
        let mut reflectors = [BodyBounds::zeroed(); BODY_CAPACITY];
        let bounds = if !self.surface || !self.profile.paths.body_optics {
            &[][..]
        } else if falls.is_empty() {
            boxes.as_slice()
        } else {
            let count = boxes.len().min(BODY_CAPACITY);
            reflectors[..count].copy_from_slice(&boxes[..count]);
            let added = falls
                .len()
                .min(BODY_CAPACITY - count - published.cavities.len());
            reflectors[count..count + added].copy_from_slice(&falls[..added]);
            &reflectors[..count + added]
        };
        let budget = quality::Budget::read(self.profile, quality);
        let mut inputs = self.fields.inputs(
            budget,
            frame,
            map.filter(|_| self.surface),
            bounds,
            water_level,
            displacement,
            roughness,
            film,
        );
        // The high slots carry interior transforms. They are never opaque
        // sources and survive turning off body reflections.
        for (i, cavity) in published.cavities.iter().enumerate() {
            cavity.pack(&mut inputs, BODY_CAPACITY - 1 - i);
        }
        inputs.shaft_extent[..2].copy_from_slice(&shaft_extent);
        inputs.trace_budget[2] = u32::from(self.mirror_stand_in);
        self.under = underwater_admitted;
        if self.under {
            inputs.dispatch = [0, 0, frame.render_extent[0], frame.render_extent[1]];
            for row in &mut inputs.mask {
                for cell in row.iter_mut().flatten() {
                    *cell |= SOURCE | UNDER;
                }
            }
        }
        // Dispatch on the radiance lattice. Each active invocation also
        // writes the distances of its full-resolution source pixels.
        let divisor = budget.gather_divisor;
        let [x, y, width, height] = inputs.dispatch;
        let low = [x / divisor, y / divisor];
        let high = [
            (x + width).div_ceil(divisor),
            (y + height).div_ceil(divisor),
        ];
        inputs.dispatch = [low[0], low[1], high[0] - low[0], high[1] - low[1]];
        self.dispatch = [
            inputs.dispatch[2].div_ceil(8),
            inputs.dispatch[3].div_ceil(8),
        ];
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&inputs));
    }

    pub(crate) fn runs(&self) -> bool {
        self.dispatch[0] != 0 && self.dispatch[1] != 0
    }

    pub(crate) fn encode(&self, pass: &mut wgpu::ComputePass<'_>, environment: &wgpu::BindGroup) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(2, environment, &[]);
        pass.set_bind_group(3, &self.group, &[]);
        pass.dispatch_workgroups(self.dispatch[0], self.dispatch[1], 1);
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.buffer.size()
    }
}
