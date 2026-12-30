//! Contributed feature surfaces, timing owners and camera samples.

use crate::features::effect::declaration::EffectGraph;
use crate::features::effect::state::EffectTime;
use crate::features::entry::FeatureEntry;
use crate::features::shadow::sun::SunCasterVolume;
use crate::features::surface::AmbientReceiverSurface;

use super::{
    ContributionFrame, ContributionPasses, DEPTH_FORMAT, MOTION_FORMAT, PreparedSynthetic,
    SCENE_FORMAT, SceneSurface,
};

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
                has_inline_sky: self.mounted.atmosphere.is_some(),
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
            environment: self.mounted.atmosphere.as_ref(),
            directional: &self.directional_buffer,
            environment_light: &self.environment_light,
            exposure: &self.mounted.exposure.samples,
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
                buffer: self.mounted.view_uniform.buffer(),
                offset: 0,
                size: wgpu::BufferSize::new(super::VIEW_BYTES as u64),
            },
            light_layout: &self.surface.light_layout,
            material_layout: &self.surface.material_layout,
            fragment_entry: self.surface.fragment_entry,
            color_formats: [SCENE_FORMAT, MOTION_FORMAT, super::REACTIVE_FORMAT],
            forward_identity: None,
            ambient_receiver: self
                .mounted
                .ambient
                .as_ref()
                .map(|_| AmbientReceiverSurface {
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
        let view = self
            .mounted
            .pending_view
            .as_ref()
            .unwrap_or(&self.mounted.view_sample);
        let view = glam::Mat4::from_cols_array_2d(&view.view_proj_columns());
        Some(self.shadow.as_ref()?.receiver_casters(view))
    }

    /// Camera facts of the view the next encode draws.
    pub(crate) fn contribution_frame(&self, render_extent: [u32; 2]) -> ContributionFrame {
        let view = self
            .mounted
            .pending_view
            .as_ref()
            .unwrap_or(&self.mounted.view_sample);
        ContributionFrame {
            view_id: self.mounted.view_id,
            time: self.effect_time,
            exposure_side: self.mounted.history.write_side(),
            environment: self
                .mounted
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
            view_uniform_offset: self
                .mounted
                .view_uniform
                .offset(self.mounted.frame_revision),
            camera: view.camera_position(),
            generation: self.key.device_generation,
            history_reset: view.history_reset(),
        }
    }
}
