//! Camera-specific state for another view of one prepared scene.

use super::{
    Arc, ExposureResolve, FrameLighting, PreparedSynthetic, RenderError, SyntheticScene,
    ViewStorage, forward, preparation, raytrace, screen_occlusion, screen_reflection,
};
use std::mem::swap;

impl ViewStorage {
    /// Identity of the parked eye.
    pub fn id(&self) -> crate::history::RenderViewId {
        self.view_id
    }
}

impl PreparedSynthetic {
    pub(crate) fn histories_settled(
        &self,
        still_frames: u32,
        eye: &crate::history::EyeAdaptation,
    ) -> bool {
        self.indirect_light_settled()
            && self
                .soft_sun
                .as_ref()
                .is_none_or(|sun| sun.settled(still_frames))
            && (self.screen_occlusion.is_none()
                || still_frames >= super::SCREEN_OCCLUSION_SETTLE_FRAMES)
            && (self.eye.is_none() || eye.settled())
    }

    /// Allocate history, exposure, frustum and light bindings for a new eye.
    /// Geometry, materials, ray structures and scene uploads stay in place.
    /// # Errors
    /// Returns an error when the scene no longer matches this preparation.
    pub fn prepare_view(
        &self,
        id: crate::history::RenderViewId,
        scene: &SyntheticScene,
    ) -> Result<ViewStorage, RenderError> {
        if id == self.view_id || scene.instances.len() != self.instance_count as usize {
            return Err(RenderError::GraphPassMismatch);
        }
        let device = self.capabilities.device();
        let queue = &self.queue;
        let exposure = f32::from_bits(self.exposure_bits);
        let mut record = scene.view.view_record(&scene.view, exposure);
        record.audience = u32::from(id.audience());
        let view_uniform = self.view_uniform.for_camera(device, queue, &record);
        let history = self.history.for_camera(
            device,
            queue,
            self.instance_upload.buffer(),
            &self
                .mesh_arena
                .buffers()
                .ok_or(RenderError::GraphPassMismatch)?
                .vertices,
            self.instance_count,
        );
        let exposure_samples = ExposureResolve::allocate_samples(device);
        let atmosphere = if let Some(air) = &self.atmosphere {
            preparation::camera_atmosphere(
                &self.capabilities,
                queue,
                scene,
                FrameLighting::Atmosphere(air.camera_frame()),
                &self.environment_light,
                &self.directional_buffer,
                &exposure_samples,
                self.cloud.as_ref(),
            )?
        } else {
            None
        };
        let light = forward::LightBindings {
            directional: &self.directional_buffer,
            environment_light: &self.environment_light,
            local: &self.local_light_buffer,
            heads: &self.cluster_head_buffer,
            indices: &self.cluster_index_buffer,
            atmosphere: atmosphere.as_ref(),
            cloud: self.cloud.as_ref(),
            weather: self.forward_weather,
            wetness: self.wetness.as_ref(),
            sun_path: self.sun_path.as_ref(),
            aerial: None,
            probes: None,
            reflections: None,
        }
        .bind(
            device,
            &self.map_light_layout,
            &exposure_samples,
            None,
            None,
            None,
            None,
            None,
        );
        let exposure_resolve = if scene.sky_overlay {
            ExposureResolve::prepare(
                device,
                &self.directional_buffer,
                &self.environment_light,
                history.serial_buffer(),
                exposure_samples,
                (self.cloud.as_ref(), atmosphere.as_ref()),
            )
        } else {
            ExposureResolve::new(
                device,
                &self.directional_buffer,
                &self.environment_light,
                history.serial_buffer(),
                exposure_samples,
                self.cloud.as_ref().zip(atmosphere.as_ref()),
            )
        };
        exposure_resolve.update(
            queue,
            scene.view.exposure_policy(exposure, atmosphere.is_some()),
        );

        let observer_sky = if !id.is_player() && self.probe_volume.is_some() {
            let mut surface = self.scene_surface(queue);
            surface.environment = atmosphere.as_ref();
            surface.exposure = &exposure_resolve.samples;
            let sky = surface
                .environment_products_with_cloud()
                .ok_or(RenderError::GraphPassMismatch)?;
            Some(Box::new(sky))
        } else {
            None
        };
        Ok(ViewStorage {
            observer_sky,
            world_owner: Arc::clone(&self.world_owner),
            view_id: id,
            owner: Arc::new(()),
            view_uniform,
            view_sample: scene.view,
            jitter_phase: 0,
            pending_view: None,
            frame_revision: 0,
            atmosphere,
            visibility: self
                .visibility
                .as_ref()
                .map(|plan| plan.for_camera(device, queue)),
            history,
            eye: self
                .eye
                .as_ref()
                .map(|eye| eye.for_camera(device, &exposure_resolve)),
            exposure: exposure_resolve,
            history_source: None,
            light,
            still_light_groups: forward::cache::LightCache::new(),
            last_lamps: Vec::new(),
            lamps_jumped: [0.0; 4],
            screen_occlusion: self
                .screen_occlusion
                .as_ref()
                .map(screen_occlusion::ScreenOcclusion::for_camera),
            screen_reflection: self
                .screen_reflection
                .as_ref()
                .map(screen_reflection::ScreenReflection::for_camera),
            soft_sun: self
                .soft_sun
                .as_ref()
                .map(raytrace::soft::SoftSun::for_camera),
            ambient: self
                .ambient
                .as_ref()
                .map(raytrace::ambient::Ambient::for_camera),
        })
    }

    /// Move the mounted camera to storage and select the other camera's
    /// histories. The next update writes this eye's uniforms on the queue.
    /// # Errors
    /// A camera from a different world or generation is refused before mutation.
    pub fn exchange_view(&mut self, next: &mut ViewStorage) -> Result<(), RenderError> {
        if !Arc::ptr_eq(&self.world_owner, &next.world_owner) {
            return Err(RenderError::GraphPassMismatch);
        }
        self.exchange_observer(next)?;
        swap(&mut self.view_id, &mut next.view_id);
        swap(&mut self.owner, &mut next.owner);
        swap(&mut self.view_uniform, &mut next.view_uniform);
        swap(&mut self.view_sample, &mut next.view_sample);
        swap(&mut self.jitter_phase, &mut next.jitter_phase);
        swap(&mut self.pending_view, &mut next.pending_view);
        swap(&mut self.frame_revision, &mut next.frame_revision);
        swap(&mut self.atmosphere, &mut next.atmosphere);
        swap(&mut self.visibility, &mut next.visibility);
        swap(&mut self.history, &mut next.history);
        swap(&mut self.exposure, &mut next.exposure);
        swap(&mut self.eye, &mut next.eye);
        swap(&mut self.history_source, &mut next.history_source);
        swap(&mut self.light, &mut next.light);
        swap(&mut self.still_light_groups, &mut next.still_light_groups);
        swap(&mut self.last_lamps, &mut next.last_lamps);
        swap(&mut self.lamps_jumped, &mut next.lamps_jumped);
        swap(&mut self.screen_occlusion, &mut next.screen_occlusion);
        swap(&mut self.screen_reflection, &mut next.screen_reflection);
        swap(&mut self.soft_sun, &mut next.soft_sun);
        swap(&mut self.ambient, &mut next.ambient);

        if let Some(visible) = &mut self.visibility {
            visible.set_active(&self.queue, self.instance_upload.drawn_count());
            if let Some(route) = &self.bucket_route {
                visible.set_member_counts(route.counts());
            }
        }
        Ok(())
    }

    /// No in-world cameras still hold a turn on the sheet.
    pub(crate) fn retire_observer(&mut self) {
        debug_assert!(self.observer_sky.is_none());
        self.shadow_pool.retire_observer();
    }

    /// Keep a single monitor history across sequential draws. Each camera
    /// brings its own sky. Exchanging a monitor must not touch the player's
    /// cluster selection, fill schedule or committed colour.
    fn exchange_observer(&mut self, next: &mut ViewStorage) -> Result<(), RenderError> {
        if next.observer_sky.is_some() && self.shadow_pool.observer.is_none() {
            let sky = self
                .scene_surface(&self.queue)
                .environment_products_with_cloud()
                .ok_or(RenderError::GraphPassMismatch)?;
            let player = self
                .probe_volume
                .as_ref()
                .ok_or(RenderError::GraphPassMismatch)?;
            self.shadow_pool.observer = Some(Box::new(
                player.for_observer(self.capabilities.device(), sky),
            ));
        }
        let Some(active) = &mut self.probe_volume else {
            return Ok(());
        };
        if let Some(sky) = &mut self.observer_sky {
            active.exchange_sky(sky);
        }
        if self.observer_sky.is_some() != next.observer_sky.is_some() {
            let retained = self
                .shadow_pool
                .observer
                .as_mut()
                .expect("prepared monitor atlas");
            // The governor controls the whole world, including pending steps.
            swap(&mut active.settings, &mut retained.settings);
            swap(active, retained);
        }
        swap(&mut self.observer_sky, &mut next.observer_sky);
        if let Some(sky) = &mut self.observer_sky {
            active.exchange_sky(sky);
        }
        Ok(())
    }
}
