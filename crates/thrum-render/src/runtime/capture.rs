//! The frame owner coordinates scene preparation and capture admission.
//! Existing leases stay with their original capture grid until returned.

#[cfg(not(target_arch = "wasm32"))]
use super::submitted_capture::Tap;
use super::{
    CreationPhase, FrameTarget, FrameWorld, PreparedRenderer, RenderWorld, SceneSource,
    submitted_capture::{Captures, SubmittedImage, capture_extent, default_source},
};
use crate::runtime_host::targets;
use crate::{
    error::frame::FrameError,
    resources::readback::{CaptureLimits, CaptureSource},
};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Enable a three-slot submitted-image tap that follows the output mode.
    /// This never renders or submits.
    /// The caller must drain images into its own bounded writer or mark them
    /// missing. Replacing a session abandons its outstanding images.
    /// # Errors
    /// Refuses an already enabled session.
    pub fn enable_submitted_capture(&mut self, session: u64) -> Result<(), FrameError> {
        self.enable_submitted_capture_with_limits(session, CaptureLimits::default())
    }

    /// Enable with a declared finite pixel-byte allowance, before allocating.
    /// After an extent or format transition, frames that exceed the allowance are omitted
    /// until the session reaches a grid and format that fit again.
    /// # Errors
    /// Refuses zero capacities, overflow, allowance exhaustion or an active session.
    pub fn enable_submitted_capture_with_limits(
        &mut self,
        session: u64,
        limits: CaptureLimits,
    ) -> Result<(), FrameError> {
        self.enable_submitted_capture_at(session, limits, None, false)
    }

    /// Enable the existing tap at a prepared engine stage. Stage changes prepare
    /// and publish replacement targets only after all ordinary frames retire.
    /// A float-mode sprite host can enable the 8-bit stage with frames in flight.
    /// A subsequent visual/extent replacement that changes the target stage
    /// refuses capture admission and increments omissions, while rendering continues.
    /// # Errors
    /// Refuses active sessions, pending frames during a stage change, invalid
    /// capacities, allowance overflow or target preparation failure.
    pub fn enable_submitted_capture_from(
        &mut self,
        session: u64,
        limits: CaptureLimits,
        source: CaptureSource,
    ) -> Result<(), FrameError> {
        self.enable_submitted_capture_at(session, limits, Some(source), false)
    }

    /// Enable a one-picture tap of the scene's light before its display curve, with its exposure
    /// and its opaque depth from the same submission, for a tool that asks about a pixel. The
    /// frame history survives the change of targets.
    /// # Errors
    /// Refuses a 2D scene, a device that cannot copy depth, an active session, pending frames, or a
    /// target preparation failure.
    pub fn enable_depth_capture(&mut self, session: u64) -> Result<(), FrameError> {
        if self.prepared.three_d().is_none() {
            return Err(FrameError::InvalidState("a 2D scene has no depth to copy"));
        }
        let limits = CaptureLimits {
            staging_slots: 1,
            cpu_buffers: 1,
            ..CaptureLimits::default()
        };
        self.enable_submitted_capture_at(session, limits, Some(CaptureSource::SceneLinear), true)?;
        if !self.active.slots[0].target.copies_depth() {
            self.disable_submitted_capture();
            return Err(FrameError::InvalidState(
                "this device cannot copy the scene's depth",
            ));
        }
        Ok(())
    }

    fn enable_submitted_capture_at(
        &mut self,
        session: u64,
        limits: CaptureLimits,
        source: Option<CaptureSource>,
        depth: bool,
    ) -> Result<(), FrameError> {
        let spec = self.captures.request(session, limits, source, depth)?;
        let source = spec.source_for_format(self.presenter.as_ref().map(|p| p.profile().format));
        let _region = self
            .creations
            .region(CreationPhase::Transition, "capture-stage");
        if source == CaptureSource::Edr && !self.is_edr() {
            return Err(FrameError::InvalidState("capture requires an EDR drawable"));
        }
        let sprite_sdr = source == CaptureSource::Sdr
            && self.is_edr()
            && matches!(self.prepared, PreparedRenderer::TwoD(_));
        let replacement = if sprite_sdr
            || source == CaptureSource::Edr
            || (self.active.slots[0].target.capture_source() == source
                && (!depth || self.active.slots[0].target.copies_depth()))
        {
            let extent = capture_extent(
                source,
                &self.active.slots[0].target,
                self.presenter.as_ref(),
                self.panes.as_ref().map(|grid| grid.window),
            );
            limits.validate(extent, source)?;
            None
        } else {
            if self.pending_frames() != 0 {
                return Err(FrameError::InvalidState(
                    "capture stage change requires retired frames",
                ));
            }
            let mut slots = targets::TargetPreparation::new(&self.prepared)
                .with_depth_copy(depth)
                .shown_on(self.destination())
                .prepare_slots(
                    &self.queue,
                    self.active.render_extent,
                    source,
                    None,
                    Some(limits),
                )?;
            targets::bind_presenter(&self.prepared, &mut slots, self.presenter.as_ref())?;
            if let Some(prepared) = self.prepared.three_d() {
                let inputs = prepared.target_inputs();
                let active = self.active.slots[0].target.require_3d()?;
                for slot in &mut slots {
                    slot.target
                        .require_3d_mut()?
                        .share_view_history(&inputs, active);
                }
            }
            Some(slots)
        };
        let target = &replacement.as_ref().unwrap_or(&self.active.slots)[0].target;
        let extent = capture_extent(
            source,
            target,
            self.presenter.as_ref(),
            self.panes.as_ref().map(|grid| grid.window),
        );
        let tap = spec.prepare(
            source,
            extent,
            self.generation,
            target,
            self.prepared.capabilities(),
            &self.queue,
        )?;
        if let Some(slots) = replacement {
            self.discard_split();
            self.active.slots = slots;
            self.presenter_generation += 1;
        }
        self.captures.install(tap);
        if sprite_sdr {
            self.sync_sprite_capture_stage();
        }
        Ok(())
    }

    /// Collect one image without waiting for GPU completion. No endpoint redraw
    /// or temporal-history change occurs. The caller polls normal GPU progress.
    /// # Errors
    /// Refuses old-device sessions and mapping failure. The interval must then
    /// be reported incomplete; lost devices are never polled here.
    pub fn try_submitted_image(&mut self) -> Result<Option<SubmittedImage>, FrameError> {
        // The tap may be drained before normal frame reports. Its timestamp
        // resolution is queue work too, and must respect native failure admission.
        self.check_native_completion()?;
        let extent = self.current_capture_extent();
        self.captures.try_image(
            &self.device,
            &self.queue,
            self.generation,
            &mut self.gate,
            extent,
        )
    }

    /// Return a writer's CPU lease to the bounded pool that issued it.
    pub fn recycle_submitted_image(&mut self, image: SubmittedImage) {
        self.captures.recycle(self.generation, image);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn switch_capture_extent(&mut self, capture: Option<Tap>) {
        self.captures.switch_extent(capture);
    }

    fn current_capture_extent(&self) -> Option<[u32; 2]> {
        let source = self.captures.source()?;
        Some(capture_extent(
            source,
            &self.active.slots[0].target,
            self.presenter.as_ref(),
            self.panes.as_ref().map(|grid| grid.window),
        ))
    }

    pub(super) fn resize_drawable_capture(&mut self) {
        if let Some(extent) = self.current_capture_extent() {
            self.captures.resize(
                self.generation,
                extent,
                matches!(self.prepared, PreparedRenderer::TwoD(_)),
            );
        }
    }

    pub(super) fn sprite_capture_source_for_format(
        &self,
        format: wgpu::TextureFormat,
    ) -> CaptureSource {
        let format = Some(format);
        self.captures
            .spec_for_generation(self.generation)
            .map_or_else(
                || default_source(format),
                |spec| spec.source_for_format(format),
            )
    }

    pub(super) fn sprite_sdr_capture_enabled(&self) -> bool {
        self.captures.matches(self.generation, CaptureSource::Sdr)
    }

    pub(super) fn sync_sprite_capture_stage(&mut self) {
        if !matches!(self.prepared, PreparedRenderer::TwoD(_)) || !self.is_edr() {
            return;
        }
        let enabled = self.sprite_sdr_capture_enabled();
        // Keep an in-flight slot's graph and image until its frame and timing
        // retire. Free slots reflect the tap state before their next recording.
        for slot in &mut self.active.slots {
            if !slot.is_pending()
                && let FrameTarget::TwoD(target) = &mut slot.target
            {
                if enabled {
                    target.enable_sdr(&self.device);
                } else {
                    target.release_sdr();
                }
            }
        }
    }

    pub(super) fn refresh_capture_capacity(&mut self) {
        self.captures.refresh(
            self.generation,
            &self.active.slots[0].target,
            self.presenter.as_ref(),
            self.panes.as_ref().map(|grid| grid.window),
            &self.device,
        );
    }

    pub(super) fn invalidate_submitted_capture(&mut self) {
        self.captures.invalidate();
    }

    /// Stop admitting copies while pending mappings drain. Does not submit or wait.
    pub fn stop_submitted_capture(&mut self) {
        self.set_submitted_capture_accepting(false);
    }

    pub(super) fn set_submitted_capture_accepting(&mut self, accepting: bool) {
        self.captures.set_accepting(accepting);
    }

    /// Number of samples omitted by ring exhaustion or unsubmitted abandonment.
    /// Any nonzero count makes continuous-image evidence incomplete.
    pub fn submitted_capture_omissions(&self) -> u64 {
        self.captures.omissions()
    }

    /// Reserved staging slots and outstanding CPU leases across the session,
    /// or no resources when capture is disabled.
    pub fn submitted_capture_usage(&self) -> Option<(usize, usize)> {
        self.captures.usage()
    }

    /// End capture without waiting for pending GPU work or mapping callbacks.
    /// wgpu retains resources needed by already submitted commands. Late
    /// callbacks own only the discarded readback mailboxes. Free sprite slots
    /// release their optional 8-bit display image here; pending slots keep it
    /// until retirement.
    pub fn disable_submitted_capture(&mut self) {
        self.captures = Captures::default();
        self.sync_sprite_capture_stage();
    }
}
