//! Prepared portable temporal resolve. One retained pair is shared by frame slots;
//! the submitted transform cursor also selects its read and publication sides.
use super::{recording::PassRecording, view::SyntheticView};
use crate::binding;
use crate::error::RenderError;
use crate::graph::PassBody;
use crate::graph::{
    Access, AccessKind, FrameGraph, PassScope, PipelineKey, ResourceDescriptor, ResourceId,
    ResourceScope,
};
use crate::pass_key::PipelineRole;
use crate::render_config::display::Reconstruction;
use crate::shader_constants::RECONSTRUCTION_WORKGROUP_EDGE;
use std::collections::BTreeSet;

const PARAM_BYTES: u64 = size_of::<crate::records::ReconstructionParams>() as u64;

#[derive(Clone)]
pub(super) struct Taau {
    pipeline: crate::device::ComputePipeline,
    full_scale: Option<crate::device::ComputePipeline>,
    /// One that blends between the texels of the history, and one for depths, which never blend.
    samplers: [wgpu::Sampler; 2],
    reference: bool,
}

pub(super) struct TaauResources {
    pub(super) output: ResourceId,
    pub(super) pass: usize,
}

pub(super) struct TaauTarget {
    pub(super) output: wgpu::TextureView,
    history: [wgpu::TextureView; 2],
    depth: [wgpu::TextureView; 2],
    params: wgpu::Buffer,
    groups: [wgpu::BindGroup; 2],
}

impl TaauTarget {
    pub(super) fn tally(&self, tally: &mut crate::memory::MemoryTally) {
        for view in std::iter::once(&self.output)
            .chain(&self.history)
            .chain(&self.depth)
        {
            tally.texture("reconstruction history", view.texture());
        }
    }
}

impl Taau {
    pub(super) fn selection(&self) -> Reconstruction {
        if self.reference {
            Reconstruction::Reference
        } else {
            Reconstruction::Taau
        }
    }
    pub(super) fn new(
        device: &crate::device::PipelineDevice,
        reference: bool,
        view_volume: bool,
    ) -> Self {
        let entries: Vec<_> = (0..=13)
            .filter(|binding| !reference || [0, 4, 6, 7, 9].contains(binding))
            .map(|binding| {
                let visibility = wgpu::ShaderStages::COMPUTE;
                match binding {
                    6..=8 => binding::storage_texture(
                        binding,
                        visibility,
                        wgpu::StorageTextureAccess::WriteOnly,
                        match binding {
                            8 => wgpu::TextureFormat::R32Float,
                            7 if reference => wgpu::TextureFormat::Rgba32Float,
                            _ => wgpu::TextureFormat::Rgba16Float,
                        },
                        wgpu::TextureViewDimension::D2,
                    ),
                    9..=11 => binding::uniform(
                        binding,
                        visibility,
                        if binding == 9 {
                            PARAM_BYTES
                        } else {
                            super::exposure::SAMPLE_BYTES
                        },
                    ),
                    12 | 13 => binding::sampler(
                        binding,
                        visibility,
                        if binding == 12 {
                            wgpu::SamplerBindingType::Filtering
                        } else {
                            wgpu::SamplerBindingType::NonFiltering
                        },
                    ),
                    _ => binding::texture(
                        binding,
                        visibility,
                        if binding == 1 {
                            wgpu::TextureSampleType::Depth
                        } else {
                            wgpu::TextureSampleType::Float {
                                filterable: binding == 4 && !reference,
                            }
                        },
                        wgpu::TextureViewDimension::D2,
                    ),
                }
            })
            .collect();
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("portable reconstruction inputs"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("portable reconstruction"),
            bind_group_layouts: &[Some(&bindings)],
            immediate_size: 0,
        });
        let shader = if reference {
            crate::features::programs::Shader::Reference
        } else if view_volume {
            crate::features::programs::Shader::VolumeReconstruction
        } else {
            crate::features::programs::Shader::Reconstruction
        }
        .compile(device, "portable TAAU");
        // Both pipelines share one layout, pass and history. The render scale
        // can change on any submitted frame, so prepare the full-scale variant
        // with the view. Never compile during a scale transition.
        let compile = |constants: &[(&str, f64)]| {
            device.compute(&wgpu::ComputePipelineDescriptor {
                label: Some("portable TAAU"),
                layout: Some(&layout),
                module: &shader,
                entry_point: Some(if reference {
                    "accumulate"
                } else {
                    "reconstruct"
                }),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants,
                    ..Default::default()
                },
                cache: None,
            })
        };
        Self {
            pipeline: compile(&[]),
            full_scale: (!reference).then(|| compile(&[("FULL_SCALE", 1.0)])),
            samplers: [wgpu::FilterMode::Linear, wgpu::FilterMode::Nearest].map(|filter| {
                device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("TAAU history"),
                    mag_filter: filter,
                    min_filter: filter,
                    ..Default::default()
                })
            }),
            reference,
        }
    }

    fn pipeline_for(&self, drawn: [u32; 2], output: [u32; 2]) -> &crate::device::ComputePipeline {
        if drawn == output
            && let Some(specialized) = &self.full_scale
        {
            return specialized;
        }
        &self.pipeline
    }

    pub(super) fn target(
        &self,
        device: &wgpu::Device,
        output: wgpu::TextureView,
        inputs: [&wgpu::TextureView; 4],
        exposure: &[wgpu::Buffer; 2],
    ) -> TaauTarget {
        let texture = |format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("submitted TAAU history"),
                    size: output.texture().size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let history = std::array::from_fn(|_| {
            texture(if self.reference {
                wgpu::TextureFormat::Rgba32Float
            } else {
                wgpu::TextureFormat::Rgba16Float
            })
        });
        let depth = std::array::from_fn(|_| texture(wgpu::TextureFormat::R32Float));
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("TAAU view parameters"),
            size: PARAM_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let groups = self.groups(
            device,
            inputs,
            (&output, &history, &depth),
            &params,
            exposure,
        );
        TaauTarget {
            output,
            history,
            depth,
            params,
            groups,
        }
    }

    fn groups(
        &self,
        device: &wgpu::Device,
        inputs: [&wgpu::TextureView; 4],
        (output, history, depth): (
            &wgpu::TextureView,
            &[wgpu::TextureView; 2],
            &[wgpu::TextureView; 2],
        ),
        params: &wgpu::Buffer,
        exposure: &[wgpu::Buffer; 2],
    ) -> [wgpu::BindGroup; 2] {
        std::array::from_fn(|write| {
            let views = [
                inputs[0],
                inputs[1],
                inputs[2],
                inputs[3],
                &history[1 - write],
                &depth[1 - write],
                output,
                &history[write],
                &depth[write],
            ];
            let mut entries: Vec<_> = views
                .iter()
                .enumerate()
                .filter(|(binding, _)| !self.reference || [0, 4, 6, 7].contains(binding))
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding: u32::try_from(binding).expect("nine textures"),
                    resource: wgpu::BindingResource::TextureView(view),
                })
                .collect();
            entries.push(wgpu::BindGroupEntry {
                binding: 9,
                resource: params.as_entire_binding(),
            });
            if !self.reference {
                entries.push(wgpu::BindGroupEntry {
                    binding: 10,
                    resource: exposure[write].as_entire_binding(),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 11,
                    resource: exposure[1 - write].as_entire_binding(),
                });
                for (binding, sampler) in (12..).zip(&self.samplers) {
                    entries.push(wgpu::BindGroupEntry {
                        binding,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    });
                }
            }
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("TAAU submitted sides"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &entries,
            })
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct TaauPlan {
    pub(super) base: PipelineKey,
    pub(super) native: bool,
    pub(super) pre_tone_writes: bool,
}

impl Taau {
    pub(super) fn declare(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        inputs: &crate::graph::ViewAttachments,
        (exposure, previous_exposure): (&ResourceId, Option<&ResourceId>),
        extent: [u32; 2],
        plan: TaauPlan,
    ) -> Result<(ResourceId, PassBody), RenderError> {
        let descriptor = |format| ResourceDescriptor::Texture {
            dimension: crate::graph::TextureKind::D2,
            width: extent[0],
            height: extent[1],
            layers: 1,
            mips: 1,
            samples: 1,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        };
        let native = plan.native;
        let mut output_descriptor = descriptor(wgpu::TextureFormat::Rgba16Float);
        if plan.pre_tone_writes
            && let ResourceDescriptor::Texture { usage, .. } = &mut output_descriptor
        {
            *usage |= wgpu::TextureUsages::RENDER_ATTACHMENT;
        }
        if native && let ResourceDescriptor::Texture { usage, .. } = &mut output_descriptor {
            *usage |= crate::features::metalfx::OUTPUT_USAGE;
        }
        let output = graph.resource(
            output_descriptor,
            if native {
                ResourceScope::Imported { initialized: true }
            } else {
                ResourceScope::Transient
            },
        )?;
        let mut accesses: Vec<_> = inputs
            .reconstruction()
            .into_iter()
            .take(if self.reference { 1 } else { 4 })
            .map(|id| Access::new(id.clone(), 0..1, AccessKind::SampledRead))
            .collect();
        accesses.push(Access::new(output.clone(), 0..1, AccessKind::StorageWrite));
        for (owner, format) in [
            (
                0x5450,
                if self.reference {
                    wgpu::TextureFormat::Rgba32Float
                } else {
                    wgpu::TextureFormat::Rgba16Float
                },
            ),
            (0x5451, wgpu::TextureFormat::R32Float),
        ] {
            if self.reference && owner == 0x5451 {
                continue;
            }
            for kind in [AccessKind::SampledRead, AccessKind::StorageWrite] {
                let id = graph.resource(
                    descriptor(format),
                    ResourceScope::History {
                        owner,
                        epoch: plan.base.device_generation,
                        initialized: true,
                    },
                )?;
                accesses.push(Access::new(id, 0..1, kind));
            }
        }
        let params = graph.resource(
            ResourceDescriptor::Buffer {
                bytes: PARAM_BYTES,
                usage: wgpu::BufferUsages::UNIFORM,
            },
            ResourceScope::Imported { initialized: true },
        )?;
        accesses.push(Access::new(params, 0..PARAM_BYTES, AccessKind::UniformRead));
        if !self.reference {
            accesses.push(Access::new(
                exposure.clone(),
                0..super::exposure::SAMPLE_BYTES,
                AccessKind::UniformRead,
            ));
            let previous_exposure = match previous_exposure {
                Some(previous) => previous.clone(),
                None => super::exposure::ExposureResolve::history_sample(
                    graph,
                    plan.base.device_generation,
                    true,
                )?,
            };
            accesses.push(Access::new(
                previous_exposure,
                0..super::exposure::SAMPLE_BYTES,
                AccessKind::UniformRead,
            ));
        }
        let key = PipelineRole::Taau.key(plan.base);
        keys.insert(key);
        Ok((
            output,
            PassBody {
                scope: PassScope::View(1),
                pipeline: Some(key),
                accesses,
                external_side_effect: true,
            },
        ))
    }
}

impl TaauTarget {
    pub(super) fn update(
        &self,
        queue: &wgpu::Queue,
        [view, previous]: [&SyntheticView; 2],
        valid: bool,
        lamps_jumped: [f32; 4],
        extent: [u32; 2],
        output: [u32; 2],
    ) {
        let matrix = |v: &SyntheticView| match v.projection {
            super::view::Projection::Perspective { view, .. } => view,
            super::view::Projection::OrthographicFixture => glam::Mat4::IDENTITY,
        };
        let current = view.view_record(previous, 1.0);
        let prior = previous.view_record(previous, 1.0);
        let [_, _, jx, jy] = current.pre_exposure_inv_exposure_jitter;
        let [_, _, px, py] = prior.pre_exposure_inv_exposure_jitter;
        let [previous_width, previous_height] = previous.jitter_extent().unwrap_or(output);
        // A held projection excludes raster jitter. A reset frame has no valid
        // predecessor, and a scale transition must still use the ordinary
        // previous-depth grid and rejection.
        let stationary = valid
            && extent == [previous_width, previous_height]
            && view.view_proj_columns() == previous.view_proj_columns();
        let record = crate::records::ReconstructionParams {
            inverse: view.inverse_view_proj_columns(),
            previous_view: matrix(previous).to_cols_array_2d(),
            view: matrix(view).to_cols_array_2d(),
            state: [
                f32::from(valid),
                f32::from(stationary),
                extent[0] as f32,
                extent[1] as f32,
            ],
            previous_extent: [previous_width as f32, previous_height as f32, 0.0, 0.0],
            lamps_jumped,
            jitter: [
                jx,
                jy,
                if view.reconstruction_reference() {
                    current.jitter_phase as f32
                } else {
                    px
                },
                py,
            ],
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&record));
    }
}

impl TaauTarget {
    /// Frame slots of one eye share history textures. Each keeps its own output and input bindings.
    pub(super) fn share_history(
        &mut self,
        taau: &Taau,
        source: &Self,
        device: &wgpu::Device,
        inputs: [&wgpu::TextureView; 4],
        exposure: &[wgpu::Buffer; 2],
    ) {
        self.history.clone_from(&source.history);
        self.depth.clone_from(&source.depth);
        self.groups = taau.groups(
            device,
            inputs,
            (&self.output, &self.history, &self.depth),
            &self.params,
            exposure,
        );
    }

    pub(super) fn encode(
        &self,
        taau: &Taau,
        drawn: [u32; 2],
        extent: [u32; 2],
        exposure_side: usize,
        recording: PassRecording<'_>,
    ) -> Result<(), RenderError> {
        let mut pass = recording.compute()?;
        pass.set_pipeline(taau.pipeline_for(drawn, extent));
        pass.set_bind_group(0, &self.groups[exposure_side], &[]);
        pass.dispatch_workgroups(
            extent[0].div_ceil(RECONSTRUCTION_WORKGROUP_EDGE),
            extent[1].div_ceil(RECONSTRUCTION_WORKGROUP_EDGE),
            1,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
