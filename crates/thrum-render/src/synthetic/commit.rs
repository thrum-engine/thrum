//! Publish the histories of a submitted scene and keep the auxiliary
//! camera, sky and probe records in step with the selected view.
use super::{
    AtmospherePrepared, DirectionalLight, OffscreenTarget, PreparedSynthetic, SyntheticView, Vec3,
    packed_light_direction,
};

impl PreparedSynthetic {
    pub(super) fn update_auxiliary_history(
        &mut self,
        queue: &wgpu::Queue,
        target: &OffscreenTarget,
        view: &SyntheticView,
        [drawn, output]: [[u32; 2]; 2],
        light_data: &DirectionalLight,
        lamps: &[super::SyntheticPointLight],
    ) {
        let history_valid = self
            .mounted
            .history
            .candidate_identity(view.history_reset())[1]
            != 0;
        if let Some(taau) = &target.taau {
            let jumped = self.mounted.lamps.prepare(lamps, view);
            taau.update(
                queue,
                [view, &self.mounted.view_sample],
                history_valid,
                jumped,
                drawn,
                output,
            );
        } else {
            self.mounted.lamps.skip();
        }
        if let Some((soft, target)) = self.mounted.soft_sun.as_mut().zip(target.soft_sun.as_ref()) {
            soft.update(
                queue,
                target,
                (view, &self.mounted.view_sample),
                drawn,
                history_valid,
                packed_light_direction(light_data),
            );
        }
        if let Some((ambient, target)) = self.mounted.ambient.as_mut().zip(target.ambient.as_ref())
        {
            ambient.update(
                queue,
                target,
                (view, &self.mounted.view_sample),
                drawn,
                history_valid,
            );
        }
        if let Some((screen, target)) = self
            .mounted
            .screen_occlusion
            .as_mut()
            .zip(target.screen_occlusion.as_ref())
        {
            screen.update(
                queue,
                target,
                (view, &self.mounted.view_sample),
                drawn,
                history_valid,
            );
        }
        if let Some((reflections, target)) = self
            .mounted
            .screen_reflection
            .as_mut()
            .zip(target.screen_reflection.as_ref())
        {
            reflections.update(
                queue,
                target,
                (view, &self.mounted.view_sample),
                drawn,
                history_valid,
            );
        }
        if let Some(probes) = self.probe_volume.as_mut() {
            let camera = Vec3::from(view.camera_position());
            let seat = self.mounted.view_id.audience().trailing_zeros() as usize;
            let sky = (
                Vec3::from_slice(&light_data.direction_to_light[..3]),
                Vec3::from_slice(&light_data.irradiance[..3]),
                self.mounted
                    .atmosphere
                    .as_ref()
                    .map_or([0.0; 2], AtmospherePrepared::overlay_state)
                    .into(),
            );
            if let Some(eyes) = self.shadow_pool.for_seat(seat) {
                if probes.must_produce(self.shadow_pool.is_driver(seat)) {
                    let metal = cfg!(target_os = "macos")
                        && self.capabilities.adapter().backend == wgpu::Backend::Metal;
                    let quality = probes.settings.knobs()[0].value;
                    if probes.held()
                        && !view.camera_cut()
                        && !self.shadow_pool.due(seat, quality, metal)
                    {
                        probes.borrow(queue, camera);
                        return;
                    }
                    let budget = self.shadow_pool.updates(quality, metal);
                    probes.update_cluster(
                        queue,
                        camera,
                        eyes.probes.center,
                        view.camera_cut(),
                        sky,
                        budget,
                    );
                } else {
                    probes.borrow(queue, camera);
                }
            } else {
                // A monitor's picture can be continuous even though another
                // camera used the shared monitor atlas in the meantime.
                let changed = self.mounted.observer_sky.is_some()
                    && !self.shadow_pool.observed(&self.mounted.owner);
                probes.update(queue, camera, view.camera_cut() || changed, sky);
            }
        }
    }

    /// A detached capture can submit the scene's first draw without advancing a camera.
    pub(crate) fn submit_programs(&mut self) {
        self.programs.submitted();
    }

    /// Publish this scene's pipelines and advance camera, transform and exposure
    /// history after successful submission.
    pub fn commit_frame(&mut self) {
        self.submit_programs();
        if let Some(atmosphere) = self.mounted.atmosphere.as_mut() {
            atmosphere.commit();
        }
        if let Some(shadow) = &self.shadow {
            shadow.kept().submitted();
        }
        if let Some(structure) = &mut self.ray_structure {
            structure.submitted();
        }
        if let Some(lamps) = &mut self.lamp_shadows {
            lamps.submitted();
        }
        if let Some(view) = self.mounted.pending_view.take() {
            if self.mounted.view_id == crate::history::RenderViewId::PRIMARY {
                self.shadow_pool.submitted();
            }
            self.mounted.view_sample = view;
            self.mounted.jitter_phase = (self.phase_of(&view) + 1) % super::view::JITTER_FRAMES;
            self.mounted.lamps.submitted();
            self.mounted.history.submitted();
            if let Some(soft) = self.mounted.soft_sun.as_mut() {
                soft.submitted();
            }
            if let Some(ambient) = &mut self.mounted.ambient {
                ambient.submitted();
            }
            if let Some(screen) = &mut self.mounted.screen_occlusion {
                screen.submitted();
            }
            if let Some(reflections) = &mut self.mounted.screen_reflection {
                reflections.submitted();
            }
            if let Some(probes) = &mut self.probe_volume {
                probes.submitted();
                if self.mounted.observer_sky.is_some() {
                    self.shadow_pool.submit_observer(&self.mounted.owner);
                }
            }
        }
    }

    /// Have a detached capture read the light that the probes hold, and leave it for the picture after
    /// it. `cut` says that they may hold another place's.
    pub(crate) fn hold_probes(&mut self, cut: bool) {
        if let Some(probes) = &mut self.probe_volume {
            let changed = self.mounted.observer_sky.is_some()
                && !self.shadow_pool.observed(&self.mounted.owner);
            probes.hold(cut || changed);
        }
    }

    /// A new surface or lighting program can change the light in any room.
    /// Keep the atlas allocations and camera ownership, but discard both the
    /// accepted light and any step recorded against the previous products.
    pub(crate) fn invalidate_probe_light(&mut self) {
        for probes in self.shadow_pool.all_mut(&mut self.probe_volume) {
            probes.invalidate();
        }
    }

    /// Draw the Sun's maps whole in the next picture.
    pub(crate) fn forget_sun_maps(&self) {
        if let Some(shadow) = &self.shadow {
            shadow.kept().forget();
        }
    }

    /// Reset temporal correspondence when the authoritative world or replay
    /// timeline changes. A later submitted view establishes fresh history.
    pub fn synchronize_history(&mut self, queue: &wgpu::Queue, epoch: u128, timeline: u64) {
        let source = (epoch, timeline);
        if self.mounted.history_source != Some(source) {
            self.mounted.history.reset(queue);
            self.forget_sun_maps();
            // A new monitor cannot discard another camera's accepted
            // schedule before it submits its own first picture.
            if (self.mounted.observer_sky.is_none()
                || self.shadow_pool.observed(&self.mounted.owner))
                && self
                    .shadow_pool
                    .is_driver(self.mounted.view_id.audience().trailing_zeros() as usize)
                && let Some(probes) = &mut self.probe_volume
            {
                probes.invalidate();
            }
            self.mounted.history_source = Some(source);
        }
    }
}
