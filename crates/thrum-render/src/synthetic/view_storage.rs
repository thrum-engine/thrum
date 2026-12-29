//! Camera-specific state for another view of one prepared scene.

use super::{
    Arc, AtmospherePrepared, ExposureResolve, FrameLighting, PreparedSynthetic, RenderError,
    SyntheticPointLight, SyntheticScene, SyntheticView, TransformHistory, VisibilityPrepared,
    forward, preparation, raytrace, screen_occlusion, screen_reflection,
};
use std::mem::swap;

/// A parked camera. Exchange it only between submissions. The opaque world
/// identity prevents pairing one scene's mesh table with another's history.
pub struct ViewStorage {
    world_owner: Arc<()>,
    view_id: crate::history::RenderViewId,
    owner: Arc<()>,
    view_buffer: wgpu::Buffer,
    view_sample: SyntheticView,
    jitter_phase: u32,
    pending_view: Option<SyntheticView>,
    frame_revision: u64,
    atmosphere: Option<AtmospherePrepared>,
    visibility: Option<VisibilityPrepared>,
    history: TransformHistory,
    exposure: ExposureResolve,
    history_source: Option<(u128, u64)>,
    light: [wgpu::BindGroup; 2],
    still_light_groups: std::sync::OnceLock<[wgpu::BindGroup; 2]>,
    last_lamps: Vec<SyntheticPointLight>,
    lamps_jumped: [f32; 4],
    screen_occlusion: Option<screen_occlusion::ScreenOcclusion>,
    screen_reflection: Option<screen_reflection::ScreenReflection>,
    soft_sun: Option<raytrace::soft::SoftSun>,
    ambient: Option<raytrace::ambient::Ambient>,
}

impl ViewStorage {
    /// Identity of the parked eye.
    pub fn id(&self) -> crate::history::RenderViewId {
        self.view_id
    }
}

impl PreparedSynthetic {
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
        let view_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("per-camera ABI2 view"),
            size: self.view_buffer.size(),
            usage: self.view_buffer.usage(),
            mapped_at_creation: false,
        });
        let exposure = f32::from_bits(self.exposure_bits);
        let mut record = scene.view.view_record(&scene.view, exposure);
        record.audience = u32::from(id.audience());
        queue.write_buffer(&view_buffer, 0, bytemuck::bytes_of(&record));
        let history = self.history.for_camera(self);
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

        Ok(ViewStorage {
            world_owner: Arc::clone(&self.world_owner),
            view_id: id,
            owner: Arc::new(()),
            view_buffer,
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
            exposure: exposure_resolve,
            history_source: None,
            light,
            still_light_groups: std::sync::OnceLock::new(),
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
        swap(&mut self.view_id, &mut next.view_id);
        swap(&mut self.owner, &mut next.owner);
        swap(&mut self.view_buffer, &mut next.view_buffer);
        swap(&mut self.view_sample, &mut next.view_sample);
        swap(&mut self.jitter_phase, &mut next.jitter_phase);
        swap(&mut self.pending_view, &mut next.pending_view);
        swap(&mut self.frame_revision, &mut next.frame_revision);
        swap(&mut self.atmosphere, &mut next.atmosphere);
        swap(&mut self.visibility, &mut next.visibility);
        swap(&mut self.history, &mut next.history);
        swap(&mut self.exposure, &mut next.exposure);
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
}
