//! Disk-free sky reflection products. All passes record into the existing
//! frame graph; generation/profile validity is owned by AtmospherePrepared.

use crate::error::RenderError;
use crate::pass_key::AtmosphereStage;
mod allocation;
pub(crate) mod programs;
use allocation::{pipeline_with_group, texture};
pub(super) use programs::{CUBE_SIZE, DFG_SIZE, MIP_COUNT, SAMPLE_BYTES};
use programs::{
    CUBE_TEXELS_PER_GROUP, DFG_WORKGROUP_EDGE, PREFILTER_CAPACITY, PREFILTER_WORKGROUP,
};

pub(crate) mod chain;

/// How levels 1 to 6 are filtered from the refresh's sky.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ReflectionFilter {
    /// A few taps, each read from the mip chain of level 0 at its own footprint.
    Chain,
    /// Every original tap, read from the sky at full resolution.
    #[default]
    Full,
}

impl ReflectionFilter {
    pub(super) const KNOB: &str = "atmosphere.reflection filter";

    pub(super) fn from_knob(value: u32) -> Self {
        if value == 0 { Self::Chain } else { Self::Full }
    }

    /// The quality control that chooses the filter, holding the shipped choice.
    pub(super) fn knob() -> crate::resources::quality::QualityKnob {
        crate::resources::quality::QualityKnob {
            name: Self::KNOB.into(),
            effect: "Sky reflection filter: 0 reads a prepared mip chain, 1 sums the original full-resolution taps",
            value: u32::from(Self::default() == Self::Full),
            range: 0..=1,
            invalidation: crate::resources::quality::QualityInvalidation::None,
            governor_steps: None,
        }
    }
}

#[derive(Clone)]
pub(super) struct ReflectionPrepared {
    pub(super) cube: wgpu::Texture,
    pub(super) dfg: wgpu::Texture,
    cube_view: wgpu::TextureView,
    dfg_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    cube_pipeline: crate::device::ComputePipeline,
    #[cfg(target_os = "macos")]
    governed_cube_pipeline: Option<crate::device::ComputePipeline>,
    cube_groups: [wgpu::BindGroup; MIP_COUNT as usize],
    dfg_pipeline: crate::device::ComputePipeline,
    dfg_group: wgpu::BindGroup,
    samples_pipeline: crate::device::ComputePipeline,
    samples_group: wgpu::BindGroup,
    samples: wgpu::Buffer,
    chain: Option<Box<chain::ReflectionChain>>,
}

impl ReflectionPrepared {
    pub(super) fn new(
        device: &crate::device::PipelineDevice,
        uniform: &wgpu::Buffer,
        charts: &[wgpu::BindGroupEntry<'_>],
        sky_sampler: &wgpu::Sampler,
    ) -> Self {
        Self::prepare(device, uniform, charts, sky_sampler, None)
    }

    pub(super) fn prepare(
        device: &crate::device::PipelineDevice,
        uniform: &wgpu::Buffer,
        charts: &[wgpu::BindGroupEntry<'_>],
        sky_sampler: &wgpu::Sampler,
        overlay: Option<(&wgpu::TextureView, [&wgpu::Buffer; 3])>,
    ) -> Self {
        let cube = texture(device, "atmosphere specular cube", CUBE_SIZE, 6, MIP_COUNT);
        let dfg = texture(device, "atmosphere DFG", DFG_SIZE, 1, 1);
        let samples = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("atmosphere prepared GGX samples"),
            size: SAMPLE_BYTES,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let cube_view = cube.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let dfg_view = dfg.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("atmosphere specular trilinear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            lod_max_clamp: (MIP_COUNT - 1) as f32,
            ..Default::default()
        });
        let cube_label = if overlay.is_some() {
            "atmosphere overlay specular prefilter"
        } else {
            "atmosphere sky specular prefilter"
        };
        let cube_shader = if overlay.is_some() {
            crate::lighting::programs::Shader::AtmosphereOverlayReflection
        } else {
            crate::lighting::programs::Shader::AtmosphereReflection
        };
        let cube_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(cube_label),
            entries: &reflection_bindings(overlay.is_some()),
        });
        let cube_pipeline = pipeline_with_group(
            device,
            cube_label,
            "reflection_main",
            cube_shader,
            &cube_layout,
        );
        // Overlay products retain the reference projection arithmetic at
        // every cadence, including when they switch per-level encoding.
        #[cfg(target_os = "macos")]
        let governed_cube_pipeline = overlay.is_none().then(|| {
            pipeline_with_group(
                device,
                "atmosphere governed specular prefilter",
                "reflection_main",
                crate::lighting::programs::Shader::AtmosphereGovernedReflection,
                &cube_layout,
            )
        });
        let cube_groups = std::array::from_fn(|mip| {
            let output = cube.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                base_mip_level: u32::try_from(mip).expect("seven prepared mips"),
                mip_level_count: Some(1),
                ..Default::default()
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("atmosphere specular mip"),
                layout: &cube_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(sky_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&output),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: samples.as_entire_binding(),
                    },
                ]
                .into_iter()
                .chain(charts.iter().cloned())
                .chain(
                    overlay
                        .into_iter()
                        .flat_map(|(view, [flags, lighting, tags])| {
                            [
                                wgpu::BindGroupEntry {
                                    binding: 5,
                                    resource: wgpu::BindingResource::TextureView(view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 6,
                                    resource: flags.as_entire_binding(),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 7,
                                    resource: lighting.as_entire_binding(),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 8,
                                    resource: tags.as_entire_binding(),
                                },
                            ]
                        }),
                )
                .collect::<Vec<_>>(),
            })
        });
        let dfg_pipeline = pipeline(
            device,
            "atmosphere DFG integration",
            "dfg_main",
            crate::lighting::programs::Shader::AtmosphereDfg,
            &[crate::binding::storage_texture(
                0,
                wgpu::ShaderStages::COMPUTE,
                wgpu::StorageTextureAccess::WriteOnly,
                wgpu::TextureFormat::Rgba16Float,
                wgpu::TextureViewDimension::D2,
            )],
        );
        let dfg_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atmosphere DFG output"),
            layout: &dfg_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&dfg_view),
            }],
        });
        let samples_pipeline = pipeline(
            device,
            "atmosphere GGX sample preparation",
            "prefilter_samples_main",
            crate::lighting::programs::Shader::AtmosphereDfg,
            &[crate::binding::storage(
                1,
                wgpu::ShaderStages::COMPUTE,
                false,
                SAMPLE_BYTES,
            )],
        );
        let samples_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atmosphere GGX sample output"),
            layout: &samples_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 1,
                resource: samples.as_entire_binding(),
            }],
        });
        Self {
            cube,
            dfg,
            cube_view,
            dfg_view,
            sampler,
            cube_pipeline,
            #[cfg(target_os = "macos")]
            governed_cube_pipeline,
            cube_groups,
            dfg_pipeline,
            dfg_group,
            samples_pipeline,
            samples_group,
            samples,
            chain: None,
        }
    }

    /// Prepare the filtered chain beside the original filter, so either can be chosen
    /// between frames. `tags` holds each level's encoding when the sky has an overlay.
    pub(super) fn attach_chain(
        &mut self,
        device: &crate::device::PipelineDevice,
        tags: Option<&wgpu::Buffer>,
    ) {
        self.chain = Some(Box::new(chain::ReflectionChain::new(
            device,
            &self.cube,
            &self.sampler,
            &self.samples,
            tags,
        )));
    }

    pub(super) fn chain_texture(&self) -> Option<&wgpu::Texture> {
        self.chain.as_deref().map(chain::ReflectionChain::texture)
    }

    pub(super) fn chain_encoding(&self) -> Option<&wgpu::Buffer> {
        self.chain.as_deref()?.encoding()
    }

    pub(super) fn sampled(&self) -> (&wgpu::TextureView, &wgpu::TextureView, &wgpu::Sampler) {
        (&self.cube_view, &self.dfg_view, &self.sampler)
    }

    pub(super) fn encode(
        &self,
        stage: AtmosphereStage,
        governed: bool,
        filter: ReflectionFilter,
        pass: &mut wgpu::ComputePass<'_>,
    ) -> Result<(), RenderError> {
        if stage == AtmosphereStage::Dfg {
            pass.set_pipeline(&self.dfg_pipeline);
            pass.set_bind_group(0, &self.dfg_group, &[]);
            let groups = DFG_SIZE.div_ceil(DFG_WORKGROUP_EDGE);
            pass.dispatch_workgroups(groups, groups, 1);
            pass.set_pipeline(&self.samples_pipeline);
            pass.set_bind_group(0, &self.samples_group, &[]);
            pass.dispatch_workgroups(
                PREFILTER_CAPACITY.div_ceil(PREFILTER_WORKGROUP),
                2 * MIP_COUNT,
                1,
            );
        } else {
            let AtmosphereStage::Reflection(mip) = stage else {
                return Err(RenderError::GraphPassMismatch);
            };
            let chain = match filter {
                ReflectionFilter::Full => None,
                ReflectionFilter::Chain => {
                    Some(self.chain.as_ref().ok_or(RenderError::GraphPassMismatch)?)
                }
            };
            if let Some(chain) = chain.filter(|_| mip > 0) {
                return chain.filter(mip, pass);
            }
            let group = self
                .cube_groups
                .get(mip as usize)
                .ok_or(RenderError::GraphPassMismatch)?;
            #[cfg(target_os = "macos")]
            let pipeline = self
                .governed_cube_pipeline
                .as_ref()
                .filter(|_| governed)
                .unwrap_or(&self.cube_pipeline);
            #[cfg(not(target_os = "macos"))]
            let pipeline = {
                let _ = governed;
                &self.cube_pipeline
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            let width = CUBE_SIZE >> mip;
            pass.dispatch_workgroups(width.div_ceil(CUBE_TEXELS_PER_GROUP), width, 6);
            if let Some(chain) = chain {
                chain.build(pass);
            }
        }
        Ok(())
    }
}

fn reflection_bindings(overlay: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
    use crate::binding;
    let compute = wgpu::ShaderStages::COMPUTE;
    let sample = wgpu::TextureSampleType::Float { filterable: true };
    let mut entries = vec![
        binding::uniform(0, compute, size_of::<crate::records::Atmosphere>() as u64),
        binding::texture(1, compute, sample, wgpu::TextureViewDimension::D2),
        binding::sampler(2, compute, wgpu::SamplerBindingType::Filtering),
        binding::storage_texture(
            3,
            compute,
            wgpu::StorageTextureAccess::WriteOnly,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureViewDimension::D2Array,
        ),
        binding::storage(4, compute, true, SAMPLE_BYTES),
    ];
    if overlay {
        entries.extend([
            binding::texture(5, compute, sample, wgpu::TextureViewDimension::Cube),
            binding::uniform(6, compute, crate::abi::light::ENVIRONMENT_BYTES),
            binding::uniform(7, compute, super::overlay::CHART_LIGHTING_BYTES),
            binding::storage(8, compute, false, super::overlay::REFLECTION_TAGS_BYTES),
        ]);
    }
    entries
}

fn pipeline(
    device: &crate::device::PipelineDevice,
    label: &str,
    entry: &str,
    source: crate::lighting::programs::Shader,
    entries: &[wgpu::BindGroupLayoutEntry],
) -> crate::device::ComputePipeline {
    let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries,
    });
    pipeline_with_group(device, label, entry, source, &group)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(in crate::atmosphere) mod tests;
