//! GPU exposure and submitted temporal-input diagnostics. No CPU metering.
use super::recording::PassRecording;
use crate::error::RenderError;
use crate::graph::PassBody;
use crate::graph::{
    Access, AccessKind, FrameGraph, GraphColorAttachment, PassScope, PipelineKey,
    ResourceDescriptor, ResourceId, ResourceScope,
};
use crate::pass_key::{PassKey, PipelineRole};
use std::collections::BTreeSet;

/// The shared submitted temporal-input qualification witness, as UTF-8 JSON.
pub const TEMPORAL_WITNESS_JSON: &str = include_str!("temporal/witness.json");

#[derive(Clone)]
pub(super) struct TemporalInputs {
    pipelines: [crate::device::RenderPipeline; 2],
}
pub(super) struct TemporalTarget {
    exposure: wgpu::TextureView,
    exposure_groups: [wgpu::BindGroup; 2],
    pub(super) witness: Option<(wgpu::TextureView, [wgpu::BindGroup; 2])>,
}
pub(super) struct TemporalResources {
    pub(super) exposure: ResourceId,
    pub(super) witness: Option<ResourceId>,
    pub(super) witness_pass: Option<usize>,
}

impl TemporalInputs {
    pub(super) fn new(device: &crate::device::PipelineDevice) -> Self {
        let shader = crate::features::programs::Shader::Temporal.compile(device, "temporal inputs");
        let exposure = [crate::binding::uniform(
            0,
            wgpu::ShaderStages::FRAGMENT,
            super::exposure::SAMPLE_BYTES,
        )];
        let witness = [
            crate::binding::texture(
                1,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Depth,
                wgpu::TextureViewDimension::D2,
            ),
            crate::binding::texture(
                2,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Float { filterable: false },
                wgpu::TextureViewDimension::D2,
            ),
            crate::binding::texture(
                3,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Float { filterable: false },
                wgpu::TextureViewDimension::D2,
            ),
        ];
        let pipelines = std::array::from_fn(|i| {
            let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("temporal inputs"),
                entries: if i == 0 { &exposure } else { &witness },
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("temporal inputs"),
                bind_group_layouts: &[Some(&group)],
                immediate_size: 0,
            });
            device.render(&wgpu::RenderPipelineDescriptor {
                label: Some("temporal inputs"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if i == 0 { "resolve" } else { "witness" }),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: if i == 0 {
                            wgpu::TextureFormat::R16Float
                        } else {
                            wgpu::TextureFormat::Rgba16Float
                        },
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        Self { pipelines }
    }

    pub(super) fn target(
        &self,
        device: &wgpu::Device,
        textures: &crate::graph::GraphTextures,
        ids: &TemporalResources,
        inputs: [&wgpu::TextureView; 3],
        samples: &[wgpu::Buffer; 2],
    ) -> Result<TemporalTarget, RenderError> {
        let view = |id| {
            textures
                .texture(id)
                .ok_or(RenderError::GraphPassMismatch)
                .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
        };
        let groups =
            |witness: bool| {
                std::array::from_fn(|side| {
                    let mut entries = if witness {
                        Vec::new()
                    } else {
                        vec![wgpu::BindGroupEntry {
                            binding: 0,
                            resource: samples[side].as_entire_binding(),
                        }]
                    };
                    if witness {
                        entries.extend(inputs.iter().enumerate().map(|(i, v)| {
                            wgpu::BindGroupEntry {
                                binding: u32::try_from(i + 1).expect("three inputs"),
                                resource: wgpu::BindingResource::TextureView(v),
                            }
                        }));
                    }
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("temporal inputs"),
                        layout: &self.pipelines[usize::from(witness)].get_bind_group_layout(0),
                        entries: &entries,
                    })
                })
            };
        Ok(TemporalTarget {
            exposure: view(&ids.exposure)?,
            exposure_groups: groups(false),
            witness: ids
                .witness
                .as_ref()
                .map(|id| Ok::<_, RenderError>((view(id)?, groups(true))))
                .transpose()?,
        })
    }
}

pub(super) struct TemporalPlan {
    pub(super) key: PipelineKey,
    pub(super) witness: bool,
}

impl TemporalPlan {
    fn temporal_key(&self, witness: bool) -> PipelineKey {
        if witness {
            PipelineRole::TemporalWitness
        } else {
            PipelineRole::TemporalExposure
        }
        .key(self.key)
    }

    pub(super) fn append(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        inputs: [&ResourceId; 3],
        exposure: &ResourceId,
        extent: [u32; 2],
    ) -> Result<TemporalResources, RenderError> {
        let mut append = |witness: bool| {
            let key = self.temporal_key(witness);
            keys.insert(key);
            let [width, height] = if witness { extent } else { [1, 1] };
            let output = graph.resource(
                ResourceDescriptor::Texture {
                    dimension: crate::graph::TextureKind::D2,
                    width,
                    height,
                    layers: 1,
                    mips: 1,
                    samples: 1,
                    format: if witness {
                        wgpu::TextureFormat::Rgba16Float
                    } else {
                        wgpu::TextureFormat::R16Float
                    },
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC,
                },
                ResourceScope::Transient,
            )?;
            let mut accesses = vec![Access::new(
                output.clone(),
                0..1,
                AccessKind::AttachmentClear,
            )];
            if !witness {
                accesses.push(Access::new(
                    exposure.clone(),
                    0..super::exposure::SAMPLE_BYTES,
                    AccessKind::UniformRead,
                ));
            }
            if witness {
                accesses.extend(
                    inputs
                        .iter()
                        .map(|id| Access::new((*id).clone(), 0..1, AccessKind::SampledRead)),
                );
            }
            let pass = graph.declare(
                if witness {
                    PassKey::TemporalWitness
                } else {
                    PassKey::TemporalExposure
                },
                PassBody {
                    scope: PassScope::View(1),
                    pipeline: Some(key),
                    accesses,
                    external_side_effect: true,
                },
            );
            Ok::<_, RenderError>((output, pass))
        };
        let (exposure, _) = append(false)?;
        let witness = self.witness.then(|| append(true)).transpose()?;
        let (witness, witness_pass) =
            witness.map_or((None, None), |(id, pass)| (Some(id), Some(pass)));
        Ok(TemporalResources {
            exposure,
            witness,
            witness_pass,
        })
    }
}

impl TemporalTarget {
    pub(super) fn encode(
        &self,
        pipelines: &TemporalInputs,
        ids: &TemporalResources,
        exposure_side: usize,
        witness: bool,
        pass: PassRecording<'_>,
    ) -> Result<(), RenderError> {
        let TemporalTarget {
            exposure,
            exposure_groups,
            witness: target,
        } = self;
        let (view, groups, id) = if witness {
            let (view, groups) = target.as_ref().ok_or(RenderError::GraphPassMismatch)?;
            (
                view,
                groups,
                ids.witness.as_ref().ok_or(RenderError::GraphPassMismatch)?,
            )
        } else {
            (exposure, exposure_groups, &ids.exposure)
        };
        let mut render = pass.render(
            [Some(GraphColorAttachment {
                resource: id,
                range: 0..1,
                view,
                clear: wgpu::Color::TRANSPARENT,
            })],
            None,
        )?;
        render.set_pipeline(&pipelines.pipelines[usize::from(witness)]);
        render.set_bind_group(0, &groups[exposure_side], &[]);
        render.draw(0..3, 0..1);
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests;
