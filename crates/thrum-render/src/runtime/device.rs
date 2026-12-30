//! Coordinate a replacement with presentation and retire the previous device's
//! frame, timing and capture state only after the candidate has been accepted.

use super::{
    CaptureSource, DevicePrepareInputs, FrameError, FrameWorld, PreparedDevice, PreparedRenderer,
    RenderWorld, SceneSource,
};
use crate::runtime_host::{device::DeviceOwner, prepare, targets};
use std::sync::Arc;

/// A split records its assembled window in SDR. A whole frame can instead
/// have a different readback stage and a depth plane, even between taps.
#[derive(Clone, Copy)]
pub(super) enum ParkedLayout {
    Split(u8),
    Whole {
        source: CaptureSource,
        copy_depth: bool,
    },
}

impl DevicePrepareInputs {
    pub(super) fn restore_targets<W: FrameWorld, V: SceneSource<W::Page>>(
        &self,
        host: &mut RenderWorld<W, V>,
        layout: ParkedLayout,
    ) -> Result<(), FrameError> {
        if !self.can_restore(host.device_owner(), host.active.render_extent) {
            return Err(FrameError::InvalidState("stale parked scene"));
        }
        match layout {
            ParkedLayout::Split(count) => host.fit_grid(count)?,
            ParkedLayout::Whole { source, copy_depth } => {
                let mut slots = targets::TargetPreparation::new(&host.prepared)
                    .with_depth_copy(copy_depth)
                    .shown_on(host.destination())
                    .prepare_slots(&host.queue, host.active.render_extent, source, None, None)?;
                targets::bind_presenter(&host.prepared, &mut slots, host.presenter.as_ref())?;
                host.active.slots = slots;
            }
        }
        host.reset_replacement_history();
        Ok(())
    }
}

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    pub(super) fn parked_layout(&self) -> Result<ParkedLayout, FrameError> {
        if let Some(grid) = &self.panes {
            let count = u8::try_from(grid.others.len() + 1).expect("at most four player views");
            return Ok(ParkedLayout::Split(count));
        }
        let slot = self
            .active
            .slots
            .first()
            .ok_or(FrameError::InvalidState("no installed frame target"))?;
        Ok(ParkedLayout::Whole {
            source: slot.target.capture_source(),
            copy_depth: slot.target.copies_depth(),
        })
    }

    fn device_owner(&self) -> DeviceOwner<'_> {
        DeviceOwner {
            device: &self.device,
            generation: self.generation,
            scene: &self.visual_owner,
        }
    }

    /// Snapshot retained scene/cooked selection for detached GPU reconstruction.
    /// This copies the finite CPU scene once per explicit recovery attempt.
    /// # Errors
    /// Returns a current camera/lighting policy refusal without changing the host.
    pub fn device_prepare_inputs(&self) -> Result<DevicePrepareInputs, FrameError> {
        self.require_ready()?;
        DevicePrepareInputs::retain(
            self.device_owner(),
            &self.prepared,
            self.scene.recipe(),
            self.active.render_extent,
            self.active.interface.as_deref(),
            || self.replacement_frame(self.active.render_extent),
        )
    }

    /// Install a complete replacement without polling/waiting on the old device.
    /// The platform supplies matching queue/capabilities during preparation and
    /// checks its candidate-loss flag and current surface lease before this call.
    /// Old slots/reports are abandoned; late callbacks retain only old mailboxes.
    /// Authority, controls, source policy and cooked selection remain owned here.
    /// # Errors
    /// Rejects stale/foreign/consumed candidates, current policy/packing refusal,
    /// or a failed Maps scene rebuild before replacing active resources.
    /// CPU/world inputs remain available.
    pub fn publish_device(&mut self, candidate: &mut PreparedDevice) -> Result<(), FrameError> {
        self.require_ready()?;
        let mut accepted = candidate.admit(self.device_owner(), &self.prepared)?;
        let extent = accepted.extent();
        let mut publication = if self.prepared.three_d().is_some() {
            let frame = self.replacement_frame(extent)?;
            #[cfg(not(target_arch = "wasm32"))]
            let staged = accepted.stage(&frame, |selection, scene, inputs| {
                self.stage_attached_3d_transition(selection, Some(scene), inputs)
            })?;
            #[cfg(target_arch = "wasm32")]
            let staged = None;
            if let Some(staged) = staged {
                staged
            } else {
                accepted.refresh(|scene, queue| {
                    self.refresh_replacement(scene, queue, &frame)
                        .map(|updated| updated.into_parts().0)
                })?
            }
        } else {
            self.source
                .sprite_view(self.world.source(), self.presentation_alpha(), extent)?
                .clip_scale(extent)
                .map_err(FrameError::Render)?;
            accepted.sprites()?
        };
        self.device_capabilities().pool().retire();
        self.retire_device_timings();
        self.ticks.retire_device();
        self.completed.retire(self.pending_frames());
        #[cfg(live_shaders)]
        self.device_capabilities()
            .site()
            .shaders()
            .retire(&self.device);
        let creations = accepted.finish(|resources| {
            // A same-size replacement still needs new MetalFX images and
            // cannot show a drawn picture left on the previous queue.
            self.making_up.discard();
            self.device = resources.device;
            self.queue = resources.queue;
            self.active.interface = resources.interface;
            self.discard_split();
            self.generation = resources.generation;
            self.submitted_clock = None;
            self.native_failed_generation = None;
            self.active.render_extent = extent;
            if let (prepare::ScenePublication::Legacy(scene, _), PreparedRenderer::TwoD(current)) =
                (&mut publication, &mut self.prepared)
                && let PreparedRenderer::TwoD(next) = &mut scene.prepared
            {
                next.inherit_world(current);
            }
            let contribution_prepared = self.install_scene_publication(publication);
            self.gate.move_to(self.prepared.capabilities().site());
            self.active.retired_slots.clear();
            self.invalidate_submitted_capture();
            self.presenter = resources.presenter;
            self.surface_output_policy = None;
            self.presenter_generation += 1;
            self.reset_replacement_history();
            self.visual_owner = Arc::new(());
            if !contribution_prepared {
                self.rebuild_contribution(crate::features::surface::Rebuild::Replacement);
            }
        });
        let retired = std::mem::replace(&mut self.creations, creations);
        #[cfg(feature = "creation-counters")]
        {
            self.retired_creations = Some(retired.retire());
        }
        drop(retired);
        Ok(())
    }
}
