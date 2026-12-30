//! The scene contribution's place in the prepared scene: its graph passes, the surface it draws
//! into and the camera facts it is given.

use crate::features::effect::EffectResources;
use crate::features::effect::access::EffectCadence;
use crate::features::effect::declaration::EffectGraph;
use crate::features::effect::state::EffectTime;
use crate::features::entry::FeatureEntry;
use crate::features::shadow::sun::SunCasterVolume;
use crate::features::surface::AmbientReceiverSurface;
use crate::graph::PassBody;
use crate::pass_key::{PassKey, PipelineRole};
use std::collections::BTreeSet;

use super::{
    ContributionFrame, ContributionPasses, DEPTH_FORMAT, MOTION_FORMAT, PreparedSynthetic,
    RenderError, SCENE_FORMAT, SceneSurface,
};
use crate::graph::ResourceId;
use crate::graph::{
    Access, AccessKind, FrameGraph, PassScope, PipelineKey, ResourceDescriptor, ResourceScope,
};

/// Extent of each contribution token resource. Tokens only order the contribution passes before
/// forward for resources the contribution owns; they are not those resources' extent, memory or
/// hazard evidence.
const CONTRIBUTION_TOKEN_BYTES: u64 = 4;

impl PreparedSynthetic {
    pub(crate) fn set_effect_graph(&mut self, graph: EffectGraph) {
        self.effect_graph = graph;
    }
    pub(crate) fn effect_graph(&self) -> &EffectGraph {
        &self.effect_graph
    }
    pub(crate) fn set_contribution_owners(&mut self, owners: crate::timing::ContributionOwners) {
        self.contribution_owners = owners;
    }
    pub(crate) fn contribution_owners(&self) -> &crate::timing::ContributionOwners {
        &self.contribution_owners
    }
    /// Tell a timing batch which systems record this scene's passes.
    pub(super) fn name_timed_systems(&self, timings: Option<&mut crate::timing::GpuTimings>) {
        let Some(timings) = timings else {
            return;
        };
        timings.time_scene(
            &self.contribution_owners,
            crate::timing::ScenePassContext {
                has_synthetic_geometry: self.has_synthetic_geometry(),
                has_inline_sky: self.atmosphere.is_some(),
            },
        );
    }
    pub(crate) fn set_effect_time(&mut self, time: EffectTime) {
        self.effect_time = time;
    }

    /// Declare the graph passes of the scene contribution drawn into this scene's targets.
    /// Targets created afterwards include them; existing targets are unchanged.
    pub(crate) fn set_contribution_passes(&mut self, passes: ContributionPasses) {
        self.contribution_passes = passes;
    }

    /// The contribution passes targets of this scene include.
    pub(crate) fn contribution_passes(&self) -> ContributionPasses {
        self.contribution_passes
    }
}

/// Resources the graph declares for this picture's ray queries.
pub(super) struct RayInputs {
    /// The hardware's own structure.
    pub(super) structure: Option<ResourceId>,
    /// The engine's trees, for a shader.
    tree: Option<ResourceId>,
}

impl RayInputs {
    /// Match the reader to the producer chosen for hit radiance.
    pub(super) fn probe_read(&self) -> Result<Access, RenderError> {
        Ok(match (&self.tree, &self.structure) {
            (Some(tree), _) => Access::new(tree.clone(), 0..1, AccessKind::StorageRead),
            (None, Some(structure)) => Access::new(structure.clone(), 0..1, AccessKind::RayQuery),
            (None, None) => return Err(RenderError::GraphPassMismatch),
        })
    }
}

impl super::SyntheticTargetInputs {
    pub(super) fn contribution_key(&self) -> PipelineKey {
        PipelineRole::ContributionCompute.key(self.key)
    }

    /// Declare the contribution's upload and compute passes before forward; forward reads what
    /// they write, so the graph orders them, and the compute pass is timed like any other.
    pub(super) fn append_contribution(
        &self,
        graph: &mut FrameGraph,
        accesses: &mut Vec<Access>,
        prepared_keys: &mut BTreeSet<PipelineKey>,
        mesh: &[Access; 2],
        overlay_inputs: &[Access],
    ) -> Result<(EffectResources, RayInputs), RenderError> {
        let passes = self.contribution_passes;
        let token = |graph: &mut FrameGraph, usage| {
            graph.resource(
                ResourceDescriptor::Buffer {
                    bytes: CONTRIBUTION_TOKEN_BYTES,
                    usage,
                },
                ResourceScope::Imported { initialized: true },
            )
        };
        let (upload, products) = if passes.upload {
            let products = token(
                graph,
                wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::STORAGE
                    | if self.ray_demand {
                        wgpu::BufferUsages::BLAS_INPUT
                    } else {
                        wgpu::BufferUsages::empty()
                    },
            )?;
            let upload = graph.declare(
                PassKey::ContributionUpload,
                PassBody {
                    scope: PassScope::View(1),
                    pipeline: None,
                    accesses: vec![Access::new(
                        products.clone(),
                        0..CONTRIBUTION_TOKEN_BYTES,
                        AccessKind::CopyWrite,
                    )],
                    external_side_effect: false,
                },
            );
            accesses.push(Access::new(
                products.clone(),
                0..CONTRIBUTION_TOKEN_BYTES,
                AccessKind::StorageRead,
            ));
            (Some(upload), Some(products))
        } else {
            (None, None)
        };
        let rays = RayInputs {
            structure: self
                .ray_structure
                .then(|| {
                    let input = products.as_ref().map(|products| {
                        Access::new(
                            products.clone(),
                            0..CONTRIBUTION_TOKEN_BYTES,
                            AccessKind::AccelerationInput,
                        )
                    });
                    super::raytrace::append_graph(graph, mesh, input)
                })
                .transpose()?,
            tree: (self.ray_tree)
                .then(|| super::raytrace::compute::append_graph(graph, upload))
                .transpose()?,
        };
        if passes.compute {
            let draws = token(
                graph,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            )?;
            let mut compute = vec![Access::new(
                draws.clone(),
                0..CONTRIBUTION_TOKEN_BYTES,
                AccessKind::StorageWrite,
            )];
            if let Some(products) = products {
                compute.push(Access::new(
                    products,
                    0..CONTRIBUTION_TOKEN_BYTES,
                    AccessKind::StorageRead,
                ));
            }
            prepared_keys.insert(self.contribution_key());
            graph.declare(
                PassKey::ContributionCompute,
                PassBody {
                    scope: PassScope::View(1),
                    pipeline: Some(self.contribution_key()),
                    accesses: compute,
                    external_side_effect: false,
                },
            );
            accesses.push(Access::new(
                draws,
                0..CONTRIBUTION_TOKEN_BYTES,
                AccessKind::IndirectRead,
            ));
        }
        let resources = self
            .effect_graph
            .append(graph, self.key, prepared_keys, overlay_inputs)?;
        if let Some(upload) = upload {
            for &draw in &resources.simulate_draws {
                graph.dependency(upload, draw)?;
            }
        }
        self.effect_graph
            .validate_draw_formats(&self.capabilities)?;
        self.effect_graph.validate_tick_texture_support(
            self.capabilities.limits(),
            self.capabilities.features(),
        )?;
        accesses.extend_from_slice(&resources.opaque_reads);
        Ok((resources, rays))
    }
}

impl PreparedSynthetic {
    /// The forward pass a [`FeatureEntry`] draws into.
    pub(crate) fn scene_surface<'a>(&'a self, queue: &'a wgpu::Queue) -> SceneSurface<'a> {
        SceneSurface {
            rebuild: crate::features::surface::Rebuild::Replacement,
            render_capacity: None,
            ray_demand: self.mesh_arena.ray_demand(),
            ray_shape_demand: self.mesh_arena.ray_shapes().is_some(),
            ray_hit_radiance_demand: self.ray_structure.is_some() && self.hit_radiance.is_some(),
            hit_radiance: (self.hit_radiance.as_ref())
                .filter(|_| self.ray_structure.is_some())
                .map(super::raytrace::HitRadianceState::products),
            #[cfg(all(feature = "creation-counters", target_os = "macos"))]
            ray_build_probe: self.ray_build_probe(),
            secondary_surfaces: Vec::new(),
            secondary_views: self.secondary.handles(),
            sun_optical_depth: self.cloud.is_some(),
            wetness: self.wetness.as_ref(),
            rain: self
                .shadow
                .as_ref()
                .is_some_and(super::shadow::ShadowPrepared::has_rain),
            sun_path: self.sun_path.as_ref(),
            cloud: self.cloud.as_ref(),
            environment: self.atmosphere.as_ref(),
            directional: &self.directional_buffer,
            environment_light: &self.environment_light,
            exposure: &self.exposure.samples,
            device: self.capabilities.device(),
            device_key: self.capabilities.key(),
            pool: self.capabilities.pool(),
            queue,
            generation: self.key.device_generation,
            adapter: self.capabilities.adapter(),
            features: self.capabilities.features(),
            downlevel: self.capabilities.downlevel(),
            limits: self.capabilities.limits().clone(),
            recipe: self
                .capabilities
                .recipe()
                .expect("scene preparation admitted this generation's recipe"),
            shader_config: self.surface.shader_config,
            shader_source: &self.surface.shader_source,
            dry_shader_source: self.surface.dry_shader_source.as_deref(),
            pipeline_layout: &self.surface.pipeline_layout,
            view_layout: &self.view_layout,
            view_entries: &self.view_entries,
            mesh_view_uniform: wgpu::BufferBinding {
                buffer: self.view_uniform.buffer(),
                offset: 0,
                size: wgpu::BufferSize::new(super::VIEW_BYTES as u64),
            },
            light_layout: &self.surface.light_layout,
            material_layout: &self.surface.material_layout,
            fragment_entry: self.surface.fragment_entry,
            color_formats: [SCENE_FORMAT, MOTION_FORMAT, super::REACTIVE_FORMAT],
            forward_identity: None,
            ambient_receiver: self.ambient.as_ref().map(|_| AmbientReceiverSurface {
                fragment_entry: super::raytrace::ambient::RECEIVER_ENTRY,
                color_format: super::raytrace::ambient::RECEIVER_FORMAT,
                depth_format: DEPTH_FORMAT,
            }),
            depth_format: DEPTH_FORMAT,
            shadow: self
                .shadow
                .as_ref()
                .map(super::shadow::ShadowPrepared::surface),
            submerged_shadow: self
                .shadow
                .as_ref()
                .and_then(super::shadow::ShadowPrepared::submerged_surface),
            lamp_shadow: self
                .lamp_shadows
                .as_ref()
                .map(super::lamp_shadows::LampShadows::faces),
            surfaces: self.surfaces.as_ref().map(super::surfaces::Prepared::stage),
        }
    }

    /// Evaluate forward observation admission against this prepared scene's capabilities,
    /// forward pipeline layout limits and contributor support.
    #[must_use]
    pub fn forward_observation_selection(
        &self,
        request: super::ForwardObservationRequest,
        contributor_supports_identity: bool,
    ) -> super::ForwardObservationSelection {
        let layout_fits = self.capabilities.limits().max_bind_groups >= 4;
        super::select_forward_observation_for_capabilities(
            request,
            &self.capabilities,
            layout_fits,
            contributor_supports_identity,
        )
    }

    /// Build a [`SceneSurface`] that offers the optional four-target forward identity
    /// surface only when `request` asks for identity and this scene's device limits,
    /// format usages, layout and contribution set admit it.
    pub fn scene_surface_with_observation<'a>(
        &'a self,
        queue: &'a wgpu::Queue,
        request: super::ForwardObservationRequest,
        contribution: &dyn FeatureEntry,
    ) -> (SceneSurface<'a>, super::ForwardObservationSelection) {
        let selection =
            self.forward_observation_selection(request, contribution.supports_forward_identity());
        let mut surface = self.scene_surface(queue);
        if selection.identity {
            surface.forward_identity = Some(super::ForwardIdentitySurface::STANDARD);
        }
        (surface, selection)
    }

    pub(crate) fn scene_surface_with_views<'a>(
        &'a self,
        queue: &'a wgpu::Queue,
        enabled: bool,
        extent: [u32; 2],
    ) -> SceneSurface<'a> {
        let mut surface = self.scene_surface(queue);
        surface.render_capacity = Some(extent);
        if enabled {
            surface.secondary_surfaces = self
                .secondary
                .slots()
                .iter()
                .enumerate()
                .map(|(index, slot)| {
                    slot.surface(index, &self.map_light_layout, &self.surface.material_layout)
                })
                .collect();
        }
        surface
    }

    /// What can shade something the view of the next encode sees.
    pub(super) fn sun_receivers(&self) -> Option<SunCasterVolume> {
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        let view = glam::Mat4::from_cols_array_2d(&view.view_proj_columns());
        Some(self.shadow.as_ref()?.receiver_casters(view))
    }

    /// Camera facts of the view the next encode draws.
    pub(crate) fn contribution_frame(&self, render_extent: [u32; 2]) -> ContributionFrame {
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        ContributionFrame {
            view_id: self.view_id,
            time: self.effect_time,
            exposure_side: self.history.write_side(),
            environment: self
                .atmosphere
                .as_ref()
                .map(crate::atmosphere::AtmospherePrepared::environment),
            view_proj: view.raster_projection().to_cols_array_2d(),
            unjittered_view_proj: view.view_proj_columns(),
            sun_layers: self
                .shadow
                .as_ref()
                .map_or_else(Default::default, |shadow| {
                    shadow.main_layers(self.cascade_casters())
                }),
            sun_casters: self.sun_receivers(),
            lamps: self
                .lamp_shadows
                .as_ref()
                .map_or_else(Default::default, super::lamp_shadows::LampShadows::reached),
            render_extent,
            view_uniform_offset: self.view_uniform.offset(self.frame_revision),
            camera: view.camera_position(),
            generation: self.key.device_generation,
            history_reset: view.history_reset(),
        }
    }
}

impl super::SceneContext<'_> {
    pub(super) fn effect(
        &mut self,
        index: usize,
        compiled: &super::CompiledPass,
    ) -> Result<(), RenderError> {
        let Some(contribution) = self.contribution.as_deref_mut() else {
            return Ok(());
        };
        let graph = self.prepared.effect_graph();
        let declaration = &graph.passes[index];
        if compiled.kind == Some(crate::graph::PassKind::Render) {
            let attachment = declaration
                .attachments()
                .next()
                .ok_or(RenderError::GraphPassMismatch)?;
            if (self.contribution_frame.time.capture
                && matches!(
                    graph.resources[attachment.resource].1,
                    ResourceScope::Persistent { .. }
                ))
                || (declaration.cadence == EffectCadence::Skippable
                    && !contribution.effect_runs(index, &self.contribution_frame))
            {
                return Ok(());
            }
            let target = contribution
                .effect_draw_target(index)
                .ok_or(RenderError::GraphPassMismatch)?;
            let color = compiled
                .single_color_attachment(&target.view, target.clear)
                .ok_or(RenderError::GraphPassMismatch)?;
            let mut pass = compiled
                .begin_render(
                    self.encoder,
                    [Some(color)],
                    None,
                    self.generation,
                    self.timings.as_deref_mut(),
                )?
                .ok_or(RenderError::GraphPassMismatch)?;
            contribution.draw_effect(index, &mut pass, &self.contribution_frame);
        } else {
            // The first of a chain that runs opens the encoder and takes the rest along.
            let mut steps = graph.chain(index);
            if steps.find(|&step| contribution.effect_runs(step, &self.contribution_frame))
                != Some(index)
            {
                return Ok(());
            }
            let mut pass = compiled
                .begin_compute(self.encoder, self.generation, self.timings.as_deref_mut())?
                .ok_or(RenderError::GraphPassMismatch)?;
            let mut encoded = vec![index];
            encoded.extend(
                steps.filter(|&step| contribution.effect_runs(step, &self.contribution_frame)),
            );
            for &step in &encoded {
                contribution.encode_effect(step, &mut pass, &self.contribution_frame);
            }
            drop(pass);
            for step in encoded {
                contribution.encode_effect_readback(step, self.encoder);
                self.overlay_written |= graph.writes_overlay(step);
            }
            return Ok(());
        }
        self.overlay_written |= graph.writes_overlay(index);
        Ok(())
    }
}
