//! Target preparation and late surface rebinding; no frame recording.
use super::{
    BucketRoute, CaptureSource, ExecutableGraph, ForwardObservationMode, ForwardObservationTarget,
    GraphTextures, NativeFrame, NativeWitnessReport, OffscreenTarget, PixelReadback, PreToneViews,
    PreparedPreToneInput, PreparedSynthetic, RenderError, SceneFamily, ScenePlan,
    SyntheticTargetInputs, SyntheticView, TargetResources, VisibilityPrepared, camera_culling,
    forward, marks, native_witness, screen_reflection, target_allocation, target_inputs, temporal,
    variants,
};
use crate::features::observation::ForwardObservationSelection;
use crate::graph::{CompiledGraph, ResourceId};
use crate::resources::presentation::{PresentError, PresentationBinding, SurfacePresenter};

use std::sync::Arc;
use wgpu::util::DeviceExt;
impl OffscreenTarget {
    pub(crate) fn bind_surface_graph(
        &mut self,
        prepared: &PreparedSynthetic,
        profile: crate::resources::presentation::SurfaceProfile,
    ) -> Result<(), RenderError> {
        self.bind_surface_graph_with_inputs(&prepared.target_inputs(), profile)
    }

    pub(crate) fn bind_surface_graph_with_inputs(
        &mut self,
        prepared: &SyntheticTargetInputs,
        profile: crate::resources::presentation::SurfaceProfile,
    ) -> Result<(), RenderError> {
        self.check_scene(&prepared.owner, prepared.key.device_generation)?;
        let capture = self.plan.capture_layout;
        let compile = |mode| {
            let compiled = prepared.compile_graph_with_observation(
                self.width,
                self.height,
                capture.source(),
                Some(profile),
                mode,
            )?;
            if capture != compiled.capture_layout {
                return Err(RenderError::GraphPassMismatch);
            }
            compiled.bind(|graph| prepared.bind_scene_graph(graph))
        };
        let next = compile(ForwardObservationMode::None)?;
        let observation = self
            .observation
            .as_ref()
            .map(|target| variants::ObservationPlans::compile(target.selection, compile))
            .transpose()?;
        let picture = next.ids.pre_tone_view(
            &self.scene_view,
            &self.temporal,
            self.native.as_deref(),
            self.taau.as_ref(),
        )?;
        let (bloom, eye, display) = self.textures.rebind(
            self.plan.storage_plan().plan(),
            next.storage_plan().plan(),
            |lookup| {
                let bloom =
                    prepared.prepare_bloom_target(&self.device, lookup, &next.ids, picture)?;
                let eye = prepared.prepare_eye_target(&self.device, picture);
                let display = prepared.prepare_target_display(
                    &self.device,
                    &next.ids,
                    picture,
                    [&self.motion_view, &self.depth],
                    (bloom.as_ref(), self.marks.as_ref()),
                )?;
                Ok::<_, RenderError>((bloom, eye, display))
            },
        )?;
        self.bloom = bloom;
        self.eye = eye;
        self.display = display;
        self.plan = next;
        if let Some((target, plans)) = self.observation.as_mut().zip(observation) {
            target.plans = plans;
        }
        Ok(())
    }

    pub(super) fn check_scene(&self, owner: &Arc<()>, generation: u64) -> Result<(), RenderError> {
        if !Arc::ptr_eq(owner, &self.prepared_owner) || self.generation != generation {
            return Err(RenderError::StaleTarget);
        }
        Ok(())
    }
}
impl TargetResources {
    /// The image that is the picture before its glow and its tone, whichever pass finishes it.
    pub(super) fn pre_tone_view<'a>(
        &self,
        scene: &'a wgpu::TextureView,
        temporal: &'a temporal::TemporalTarget,
        native: Option<&'a crate::resources::native::NativeBinding>,
        taau: Option<&'a super::taau::TaauTarget>,
    ) -> Result<&'a wgpu::TextureView, RenderError> {
        Ok(
            if self.temporal.witness.as_ref() == Some(&self.pre_tone.colour) {
                &temporal
                    .witness
                    .as_ref()
                    .ok_or(RenderError::GraphPassMismatch)?
                    .0
            } else if let Some(native) = native {
                native.output_view()
            } else if let Some(taau) = taau {
                &taau.output
            } else {
                scene
            },
        )
    }
}

impl SyntheticTargetInputs {
    pub(super) fn prepare_bloom_target(
        &self,
        device: &wgpu::Device,
        textures: crate::graph::TextureLookup<'_>,
        ids: &TargetResources,
        picture: &wgpu::TextureView,
    ) -> Result<Option<super::camera_bloom::BloomTarget>, RenderError> {
        match (&self.bloom, &ids.bloom) {
            (Some(pipelines), Some(resources)) => {
                let active_view = self.pending_view.unwrap_or(self.view_sample);
                Ok(Some(super::camera_bloom::BloomTarget::new(
                    device,
                    pipelines,
                    textures,
                    resources,
                    picture,
                    active_view.camera_effects().bloom_intensity,
                )?))
            }
            (None, None) => Ok(None),
            _ => Err(RenderError::GraphPassMismatch),
        }
    }

    /// Bind the eye to the picture.
    pub(super) fn prepare_eye_target(
        &self,
        device: &wgpu::Device,
        picture: &wgpu::TextureView,
    ) -> Option<super::camera_eye::EyeTarget> {
        self.eye.as_ref().map(|eye| {
            super::camera_eye::EyeTarget::new(device, eye, picture, &self.exposure_samples)
        })
    }

    pub(super) fn prepare_target_display(
        &self,
        device: &wgpu::Device,
        ids: &TargetResources,
        picture: &wgpu::TextureView,
        [motion, depth]: [&wgpu::TextureView; 2],
        (bloom, marks): (
            Option<&super::camera_bloom::BloomTarget>,
            Option<&marks::Target>,
        ),
    ) -> Result<PreparedPreToneInput, RenderError> {
        self.display.prepare_input(
            device,
            ids.pre_tone.clone(),
            PreToneViews {
                colour: picture,
                motion,
                exposure: &self.exposure_samples,
                glow: bloom.map(super::camera_bloom::BloomTarget::glow),
                made: Some(super::display::MadeViews {
                    depth,
                    marks: marks.map(marks::Target::seen),
                }),
            },
        )
    }

    pub(super) fn prepare_target_volume(&self, device: &wgpu::Device) -> Option<wgpu::BindGroup> {
        self.atmosphere.as_ref()?.prepare_volume_scene_group(
            device,
            self.shadow
                .as_ref()
                .map(|sun| (&sun.samples, &sun.maps.array_view)),
            self.cloud.as_ref(),
        )
    }
}

impl OffscreenTarget {
    /// Submitted reconstruction diagnostic, prepared only for a declared reader.
    pub fn temporal_witness(&self) -> Option<&wgpu::Texture> {
        self.textures
            .texture(self.plan.ids.temporal.witness.as_ref()?)
    }
}

impl SyntheticTargetInputs {
    pub(super) fn prepare_taau_target(
        &self,
        device: &wgpu::Device,
        textures: &GraphTextures,
        ids: &TargetResources,
        inputs: [&wgpu::TextureView; 4],
        native: Option<&crate::resources::native::NativeBinding>,
    ) -> Result<Option<super::taau::TaauTarget>, RenderError> {
        ids.taau
            .as_ref()
            .map(|ids| {
                let output =
                    if let Some(native) = native.filter(|_| self.view_sample.requests_metalfx()) {
                        native.output_view().clone()
                    } else {
                        textures
                            .texture(&ids.output)
                            .ok_or(RenderError::GraphPassMismatch)?
                            .create_view(&wgpu::TextureViewDescriptor::default())
                    };
                Ok(self
                    .taau
                    .as_ref()
                    .ok_or(RenderError::GraphPassMismatch)?
                    .target(device, output, inputs, &self.exposure_samples))
            })
            .transpose()
    }
}

impl OffscreenTarget {
    pub(crate) fn share_view_history(&mut self, prepared: &SyntheticTargetInputs, first: &Self) {
        self.share_visibility_history(prepared, first);
        self.share_screen_history(prepared, first);
        if let (Some(taau), Some(target), Some(source)) =
            (&prepared.taau, &mut self.taau, &first.taau)
        {
            target.share_history(
                taau,
                source,
                &self.device,
                [
                    &self.scene_view,
                    &self.depth,
                    &self.motion_view,
                    &self.reactive_view,
                ],
                &prepared.exposure_samples,
            );
        }
    }
}

impl PreparedSynthetic {
    pub(crate) fn target_inputs(&self) -> SyntheticTargetInputs {
        SyntheticTargetInputs {
            view_id: self.mounted.view_id,
            capabilities: self.capabilities.clone(),
            key: self.key,
            owner: Arc::clone(&self.mounted.owner),
            native: self.native.clone(),
            temporal_inputs: self.temporal_inputs,
            temporal: self.temporal.clone(),
            taau: self.taau.clone(),
            cloud: self.cloud.clone(),
            sun_path: self.sun_path.is_some(),
            classes: self.classes.clone(),
            view_sheet: self.monitors.is_some(),
            row_base_colour_slots: self
                .row_materials
                .as_ref()
                .map_or(0, super::mesh_rows::material::RowMaterials::import_count),
            mesh_buffers: self.mesh_arena.buffers().expect("prepared arena").clone(),
            ray_demand: self.mesh_arena.ray_demand(),
            ray_structure: self.ray_structure.is_some(),
            ray_tree: self.ray_tree.is_some(),
            ray_hit_radiance: self.hit_radiance.is_some(),
            probe_volume: self.probe_volume.is_some(),
            traced_view: self.traced_view.is_some(),
            traced_reflection_view: self.traced_reflection_view.is_some(),
            uses_shadow_rays: self.uses_shadow_rays(),
            lamp_maps: self.shadow_selection.lamps,
            screen_occlusion: self
                .mounted
                .screen_occlusion
                .as_ref()
                .map(|screen| screen.pipelines.clone()),
            bloom: self.bloom.clone(),
            eye: self.mounted.eye.clone(),
            screen_reflection: self
                .mounted
                .screen_reflection
                .as_ref()
                .map(|screen| screen.pipelines.clone()),
            ambient: self
                .mounted
                .ambient
                .as_ref()
                .map(|ambient| ambient.pipelines().clone()),
            soft_sun: self
                .mounted
                .soft_sun
                .as_ref()
                .map(|soft| soft.pipelines().clone()),
            bucket_route: self.bucket_route.as_ref().map(BucketRoute::target_members),
            surfaces: self
                .surfaces
                .as_ref()
                .map(|surfaces| surfaces.lighting().clone()),
            marks: self.marks.clone(),
            caster_culling: self
                .caster_culling
                .as_ref()
                .map(|(culling, _)| culling.clone()),
            display: self.display.clone(),
            interface_inputs: self.interface_inputs.clone(),
            view_layout: (*self.view_layout).clone(),
            view_buffer: self.mounted.view_uniform.buffer().clone(),
            view_sample: self.mounted.view_sample,
            pending_view: self.mounted.pending_view,
            frame_revision: self.mounted.frame_revision,
            directional_buffer: self.directional_buffer.clone(),
            environment_light: self.environment_light.clone(),
            cluster_bounds_bytes: self
                .cluster_compute
                .as_ref()
                .map(|compute| compute.bounds.size()),
            exposure_samples: self.mounted.exposure.samples.clone(),
            instance_buffer: self.instance_upload.buffer().clone(),
            history_serials: self.mounted.history.serial_buffer().clone(),
            material_bytes: self.material_bytes,
            instance_bytes: self.instance_bytes,
            instance_count: self.instance_count,
            local_light_bytes: self.local_light_bytes,
            cluster_head_bytes: self.cluster_head_bytes,
            cluster_index_bytes: self.cluster_index_bytes,
            shadow: self
                .shadow
                .as_ref()
                .map(target_inputs::TargetSun::from_shadow),
            sun_cascade_count: self.shadow_cascade_count(),
            sun_outline_count: self.shadow_outline_count(),
            near_suns: self
                .shadow
                .as_ref()
                .map_or(0, super::ShadowPrepared::near_views),
            air_shadow: self.air_shadow.clone(),
            atmosphere: self.mounted.atmosphere.clone(),
            contribution_passes: self.contribution_passes,
            effect_graph: self.effect_graph.clone(),
            visibility: self.mounted.visibility.clone(),
            stars: self.stars.clone(),
            secondary: self.secondary.slots().to_vec(),
        }
    }

    /// Timestamped scene passes in this scene's compiled graph: the most render
    /// and compute passes any of its day, night, scene or readback variants
    /// holds. The surface consumer is counted by its presenter. Zero only when
    /// the graph does not compile, which timing refuses as an invalid capacity.
    /// This compiles the scene's graphs, so call it to size a batch once; a
    /// frame host's slots read the count from their targets' compiled graphs.
    pub fn scene_pass_count(&self) -> u32 {
        self.target_inputs()
            .compile_graph(1, 1, CaptureSource::Sdr, None)
            .ok()
            .and_then(|compiled| u32::try_from(compiled.pipeline_pass_count()).ok())
            .unwrap_or(0)
    }
}

impl PreparedSynthetic {
    pub(super) fn check_owner(&self, target: &OffscreenTarget) -> Result<(), RenderError> {
        target.check_scene(&self.mounted.owner, self.key.device_generation)
    }

    pub(super) fn check_target(&self, target: &OffscreenTarget) -> Result<(), RenderError> {
        self.check_owner(target)?;
        if target.frame_revision != self.mounted.frame_revision {
            return Err(RenderError::StaleTarget);
        }
        Ok(())
    }

    /// Inspect the prepared scene or its scene-plus-readback graph.
    /// # Errors
    /// Refuses a stale target generation or invalid typed resource/pass declarations.
    pub fn graph(
        &self,
        target: &OffscreenTarget,
        readback: bool,
    ) -> Result<CompiledGraph, RenderError> {
        self.check_target(target)?;
        Ok(target.graph(readback).plan().clone())
    }

    pub(crate) fn inspect_owned_graph(
        &self,
        target: &OffscreenTarget,
        readback: bool,
    ) -> Result<CompiledGraph, RenderError> {
        self.check_owner(target)?;
        Ok(target.graph(readback).plan().clone())
    }
}

impl OffscreenTarget {
    /// Allocate a nonempty bounded target and display bind group from
    /// one prepared view's generation, on the executor's device. The
    /// prepared view retains both pipelines across resize and additional targets.
    /// # Errors
    /// Refuses empty/overflowing targets or extents beyond the device limits.
    pub fn new(
        device: &wgpu::Device,
        prepared: &PreparedSynthetic,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        Self::with_capture_source(device, prepared, width, height, CaptureSource::Sdr)
    }

    /// Prepare a target whose capture graph reads the declared engine stage.
    /// Normal targets retain the SDR graph and texture usage.
    /// # Errors
    /// Refuses invalid extents or a foreign device, as [`Self::new`].
    pub fn with_capture_source(
        device: &wgpu::Device,
        prepared: &PreparedSynthetic,
        width: u32,
        height: u32,
        capture_source: CaptureSource,
    ) -> Result<Self, RenderError> {
        let inputs = prepared.target_inputs();
        if !inputs.capabilities.matches(device) {
            return Err(RenderError::StaleTarget);
        }
        let compiled = inputs.compile_graph(width, height, capture_source, None)?;
        Self::from_compiled_graph(device, &inputs, [width, height], compiled)
    }

    pub(crate) fn from_compiled_graph(
        device: &wgpu::Device,
        prepared: &SyntheticTargetInputs,
        extent: [u32; 2],
        compiled: variants::CompiledScene,
    ) -> Result<Self, RenderError> {
        Self::from_compiled_graph_with_observation(
            device,
            prepared,
            extent,
            compiled,
            ForwardObservationSelection::default(),
            None,
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "prepares the scene attachments in dependency order"
    )]
    pub(crate) fn from_compiled_graph_with_observation(
        device: &wgpu::Device,
        prepared: &SyntheticTargetInputs,
        [width, height]: [u32; 2],
        compiled: variants::CompiledScene,
        observation_selection: ForwardObservationSelection,
        mut flight: Option<&mut crate::graph::ViewGraphSlot>,
    ) -> Result<Self, RenderError> {
        if !prepared.capabilities.matches(device)
            || flight
                .as_ref()
                .is_some_and(|slot| !slot.belongs_to(prepared.capabilities.key()))
        {
            return Err(RenderError::StaleTarget);
        }
        let recipe = prepared
            .capabilities
            .recipe()
            .map_err(RenderError::Recipe)?;
        target_allocation::started();
        let day_depth = compiled.prepare_day_depth(
            device,
            recipe,
            width,
            height,
            observation_selection.depth,
            flight.as_deref_mut(),
        );
        let ids = &compiled.ids;
        let textures = GraphTextures::with_options(
            device,
            compiled.storage_plan(),
            recipe,
            prepared.interface_inputs.as_ref().map(|_| &ids.output),
            observation_selection.depth.then_some(&ids.depth),
            observation_selection.identity.then_some(&ids.reactive),
            flight,
        );
        let texture_view = |id: &ResourceId| {
            textures
                .texture(id)
                .ok_or(RenderError::GraphPassMismatch)
                .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
        };
        let view = texture_view(&ids.output)?;
        let interface_view = prepared
            .interface_inputs
            .as_ref()
            .map(|_| crate::sprite::interface::sdr_view(view.texture()));
        let depth = texture_view(&ids.depth)?;
        let scene_view = texture_view(&ids.scene)?;
        let motion_view = texture_view(&ids.motion)?;
        let reactive_view = texture_view(&ids.reactive)?;
        let effects = crate::features::effect::target::TargetEffects::new(
            device,
            &prepared.effect_graph,
            &textures,
            &ids.scene,
            &depth,
            ids.refraction.as_ref(),
            &ids.after_opaque_images,
        )?;
        let soft_sun = prepared
            .soft_sun
            .as_ref()
            .zip(ids.soft_sun.as_ref())
            .map(|(pipelines, ids)| {
                pipelines.target(
                    device,
                    &textures,
                    ids,
                    [&depth, &motion_view],
                    &prepared.directional_buffer,
                    [width, height],
                )
            })
            .transpose()?;
        let ambient_receiver_view = ids
            .ambient_receiver
            .as_ref()
            .map(texture_view)
            .transpose()?;
        let ambient = prepared
            .ambient
            .as_ref()
            .zip(ambient_receiver_view.as_ref())
            .map(|(pipelines, receiver)| {
                pipelines.target(device, &depth, &motion_view, receiver, [width, height])
            });
        let screen_occlusion = prepared
            .screen_occlusion
            .as_ref()
            .zip(ids.screen_occlusion.as_ref())
            .map(|(pipelines, ids)| {
                pipelines.target(
                    device,
                    &textures,
                    ids,
                    [&depth, &motion_view, &scene_view],
                    &prepared.exposure_samples,
                    [width, height],
                )
            })
            .transpose()?;
        let screen_reflection = prepared.screen_reflection.as_ref().map(|pipelines| {
            screen_reflection::Target::new(
                device,
                pipelines,
                [width, height],
                [&scene_view, &depth, &motion_view],
                &prepared.exposure_samples,
            )
        });
        let surfaces = (prepared.surfaces.as_ref())
            .zip(ids.surfaces.as_ref())
            .map(|(lighting, ids)| lighting.target(device, &textures, ids))
            .transpose()?;
        let marks = (prepared.marks.as_ref())
            .zip(ids.marks.as_ref())
            .map(|(_, ids)| marks::Target::new(device, &textures, ids, [width, height]))
            .transpose()?;
        let temporal = prepared.temporal.target(
            device,
            &textures,
            &ids.temporal,
            [&depth, &motion_view, &reactive_view],
            &prepared.exposure_samples,
        )?;
        let (stars, draw_stars) = prepared.prepare_star_target(device, &depth, [width, height]);
        let native = prepared
            .native
            .as_ref()
            .zip(ids.native.as_ref())
            .map(|(provider, declaration)| provider.bind(&textures, declaration, prepared.view_id))
            .transpose()?;
        let taau = prepared.prepare_taau_target(
            device,
            &textures,
            ids,
            [&scene_view, &depth, &motion_view, &reactive_view],
            native.as_deref(),
        )?;
        let picture =
            ids.pre_tone_view(&scene_view, &temporal, native.as_deref(), taau.as_ref())?;
        let bloom = prepared.prepare_bloom_target(device, textures.lookup(), ids, picture)?;
        let eye = prepared.prepare_eye_target(device, picture);
        let display = prepared.prepare_target_display(
            device,
            ids,
            picture,
            [&motion_view, &depth],
            (bloom.as_ref(), marks.as_ref()),
        )?;
        let aux = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("synthetic target view aux"),
            contents: &prepared
                .pending_view
                .unwrap_or(prepared.view_sample)
                .pack_aux(width, height),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let prepass_depth = ids
            .prepass_depth
            .as_ref()
            .map(|id| {
                textures
                    .texture(id)
                    .map(|texture| {
                        (
                            id.clone(),
                            texture.create_view(&wgpu::TextureViewDescriptor::default()),
                        )
                    })
                    .ok_or(RenderError::GraphPassMismatch)
            })
            .transpose()?;
        let (visibility, occlusion) = prepared.camera_visibility_target(
            device,
            prepass_depth.as_ref().map(|(_, view)| view),
            [width, height],
        );
        let visible = match (&prepared.bucket_route, &visibility, &prepared.visibility) {
            (Some(_), Some(target), Some(culling)) => Some(wgpu::BindGroupEntry {
                binding: forward::bindings::VISIBLE_BINDING,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: target.visible(),
                    offset: 0,
                    size: culling.segment_bytes().and_then(wgpu::BufferSize::new),
                }),
            }),
            (Some(route), _, _) => Some(route.members_entry(forward::bindings::VISIBLE_BINDING)),
            (None, ..) => forward::bindings::visible_entry(visibility.as_ref()),
        };
        let view_entries = forward::bindings::entries(
            &prepared.view_buffer,
            &aux,
            visible,
            prepared
                .shadow
                .as_ref()
                .map(target_inputs::TargetSun::bindings),
            prepared.air_shadow.as_ref(),
        );
        let secondary = prepared
            .secondary
            .iter()
            .zip(&ids.secondary)
            .map(|(slot, ids)| {
                slot.target(
                    device,
                    &view_entries,
                    prepared.bucket_route.as_ref(),
                    prepared
                        .surfaces
                        .as_ref()
                        .map(|lighting| (&prepared.view_layout, lighting)),
                    ids,
                    &textures,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let view_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("synthetic view and target aux"),
            layout: &prepared.view_layout,
            entries: &view_entries,
        });
        let occlusion = camera_culling::prepass_view_group(
            device,
            &prepared.view_layout,
            &view_entries,
            occlusion,
            prepass_depth,
        );
        let plan = compiled.bind(|graph| prepared.bind_scene_graph(graph))?;
        let observation = ForwardObservationTarget::prepare(
            device,
            [width, height],
            observation_selection,
            |mode| {
                prepared
                    .compile_graph_with_observation(
                        width,
                        height,
                        plan.capture_layout.source(),
                        None,
                        mode,
                    )?
                    .bind(|graph| prepared.bind_scene_graph(graph))
            },
        )?;
        Ok(Self {
            draws: crate::device::draws::DrawCounts::default(),
            secondary,
            native,
            effects,
            soft_sun,
            ambient,
            screen_occlusion,
            bloom,
            eye,
            screen_reflection,
            device: device.clone(),
            prepared_owner: Arc::clone(&prepared.owner),
            plan,
            observation,
            draw_stars,
            textures,
            view,
            interface_view,
            scene_view,
            motion_view,
            reactive_view,
            ambient_receiver_view,
            surfaces,
            marks,
            temporal,
            taau,
            display,
            view_bind_group,
            aux_buffer: aux,
            volume_group: prepared.prepare_target_volume(device),
            shadow: prepared.shadow.as_ref().map(|sun| sun.maps.clone()),
            air_shadow: prepared
                .air_shadow
                .as_ref()
                .map(|air| air.heights().clone()),
            visibility,
            occlusion,
            culling_stats: camera_culling::CullingStats::new(
                device,
                prepared.camera_culling(),
                prepared.visibility.as_ref().map_or(
                    crate::visibility::ARGS_BYTES,
                    VisibilityPrepared::args_bytes,
                ),
                prepared.counted_suns(),
            ),
            stars,
            depth,
            day_depth,
            drawn: [width, height],
            #[cfg(feature = "creation-counters")]
            border_witness: None,
            width,
            height,
            generation: prepared.key.device_generation,
            frame_revision: prepared.frame_revision,
        })
    }
}

impl SurfacePresenter {
    /// Prepare a reusable binding to a target from this device generation.
    /// # Errors
    /// Refuses a stale target or a target with a different source extent.
    pub(crate) fn bind_target(
        &self,
        device: &wgpu::Device,
        target: &OffscreenTarget,
    ) -> Result<PresentationBinding, PresentError> {
        if !target.belongs_to_device(device) {
            return Err(PresentError::StaleTarget);
        }
        self.bind_source(device, target.device_generation(), target.output_view())
    }
}

impl OffscreenTarget {
    pub(crate) fn reconstruction_motion(&self) -> &wgpu::Texture {
        self.motion_view.texture()
    }

    /// What the last picture, of `view`, was drawn from.
    pub(crate) fn drawn_from(&self, view: &SyntheticView) -> crate::history::Drawn<'_> {
        crate::history::Drawn {
            depth: &self.depth,
            motion: &self.motion_view,
            extent: self.drawn,
            camera: view.lens_angles(),
            seconds: view.picture_seconds(),
            reset: view.history_reset(),
        }
    }

    /// Air-shadow height field, when CPU readback was requested at preparation.
    #[cfg(all(feature = "creation-counters", target_os = "macos"))]
    #[must_use]
    pub fn air_shadow_witness(&self) -> Option<&wgpu::Texture> {
        let texture = self.air_shadow.as_ref()?;
        texture
            .usage()
            .contains(wgpu::TextureUsages::COPY_SRC)
            .then_some(texture)
    }

    #[cfg(feature = "creation-counters")]
    pub(crate) fn shadow_witness(&self) -> Option<&wgpu::Texture> {
        let texture = self.shadow.as_ref()?.array_view.texture();
        texture
            .usage()
            .contains(wgpu::TextureUsages::COPY_SRC)
            .then_some(texture)
    }

    pub(crate) fn reserve_native(
        &self,
        view: &SyntheticView,
    ) -> Result<Option<NativeFrame>, RenderError> {
        self.native
            .as_ref()
            .map(|native| {
                let values = view.native_content([self.width, self.height])?;
                native.reserve(view.history_reset(), values)
            })
            .transpose()
    }

    /// Diagnostic provider outcomes for this extent/generation, when enabled.
    #[must_use]
    pub fn native_witness_report(&self) -> Option<NativeWitnessReport> {
        self.native.as_deref().and_then(native_witness::report)
    }
    /// Timed passes in this target's largest compiled graph: the timestamp
    /// pairs one frame on it can write. Read from the graphs compiled with the
    /// target, so it builds nothing.
    pub(crate) fn timed_pass_count(&self) -> u32 {
        let plans = self
            .observation
            .iter()
            .flat_map(|observation| observation.plans.iter());
        let count = std::iter::once(&self.plan)
            .chain(plans)
            .map(ScenePlan::<ExecutableGraph<SceneFamily>>::pipeline_pass_count)
            .max()
            .unwrap_or(0);
        crate::pass_key::pass_index(count)
    }

    pub(super) fn graph(&self, readback: bool) -> &ExecutableGraph<SceneFamily> {
        self.plan.graph(self.draw_stars, readback)
    }

    pub(super) fn graph_for(
        &self,
        readback: bool,
        mode: ForwardObservationMode,
    ) -> Result<(&ExecutableGraph<SceneFamily>, &TargetResources), RenderError> {
        let plan = match mode {
            ForwardObservationMode::None => &self.plan,
            _ => self
                .observation
                .as_ref()
                .and_then(|target| target.plans.get(mode))
                .ok_or(RenderError::GraphPassMismatch)?,
        };
        Ok((plan.graph(self.draw_stars, readback), &plan.ids))
    }

    pub(crate) fn capture_source(&self) -> CaptureSource {
        self.plan.capture_layout.source()
    }

    pub(crate) fn capture_extent(&self) -> [u32; 2] {
        self.plan.capture_layout.extent()
    }

    pub(super) fn set_drawn_viewport(&self, pass: &mut wgpu::RenderPass<'_>) {
        let [_, _, width, height] = self.forward_rect();
        if self.drawn != self.extent() {
            pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
            pass.set_scissor_rect(0, 0, width, height);
        }
    }

    pub(crate) fn forward_rect(&self) -> [u32; 4] {
        [0, 0, self.drawn[0], self.drawn[1]]
    }

    pub(crate) fn reconstruction_extent(&self) -> Option<[u32; 2]> {
        let output = if let Some(native) = &self.native {
            native.output_view()
        } else {
            &self.taau.as_ref()?.output
        };
        let texture = output.texture();
        Some([texture.width(), texture.height()])
    }

    /// Target extent in pixels.
    pub fn extent(&self) -> [u32; 2] {
        [self.width, self.height]
    }
    pub(crate) fn texture_allocation(&self) -> (u32, u64) {
        let (count, bytes) = self.textures.allocation();
        let extra = u64::from(self.day_depth.is_some());
        let identity = u64::from(self.identity_texture().is_some());
        let soft_textures =
            4 * (u32::from(self.soft_sun.is_some()) + u32::from(self.ambient.is_some()));
        (
            count
                + u32::from(self.day_depth.is_some())
                + u32::from(self.identity_texture().is_some())
                + soft_textures,
            bytes
                + (extra + identity) * u64::from(self.width) * u64::from(self.height) * 4
                + self.sun_penumbra_history_bytes()
                + if self.ambient.is_some() {
                    u64::from(self.width) * u64::from(self.height) * 48
                } else {
                    0
                },
        )
    }

    /// Actual depth, scene, motion and output texture dimensions for diagnostics.
    pub(crate) fn attachment_extents(&self) -> [[u32; 2]; 4] {
        [
            &self.plan.ids.depth,
            &self.plan.ids.scene,
            &self.plan.ids.motion,
            &self.plan.ids.output,
        ]
        .map(|id| {
            let texture = self
                .textures
                .texture(id)
                .expect("compiled target owns each attachment");
            [texture.width(), texture.height()]
        })
    }
    pub(crate) fn output_view(&self) -> &wgpu::TextureView {
        &self.view
    }
    pub(crate) fn device_generation(&self) -> u64 {
        self.generation
    }
    pub(crate) fn belongs_to_device(&self, device: &wgpu::Device) -> bool {
        self.device == *device
    }
    /// Allocate one bounded CPU readback slot for this exact generation/grid.
    pub fn readback(&self, device: &wgpu::Device) -> PixelReadback {
        PixelReadback::new(
            device,
            self.generation,
            self.plan.capture_layout,
            "synthetic pixel readback",
        )
    }
}
