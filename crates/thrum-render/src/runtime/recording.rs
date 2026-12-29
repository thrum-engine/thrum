//! Reserve and record one scene candidate before drawable acquisition.

#[cfg(any(target_os = "macos", target_os = "ios"))]
use super::NativeFrame;
use super::{CaptureSource, PreparedSynthetic, RenderViewId};
use super::{
    Clock, CommandRecording, FrameError, FrameTarget, FrameWorld, Instant, PreparedRenderer,
    PreparedSample, RecordedScene, RenderError, RenderWorld, SceneSource, command_recording,
    submitted_capture,
};

/// The labels of the encoders that record a picture and the work of its ticks. What they record may be
/// thrown away before it is submitted, and is then recorded anew. Every other encoder's work is done once.
pub const PICTURE_ENCODERS: [&str; 2] = ["picture", "tick submission"];

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    pub(super) fn encode_scene_only(
        &mut self,
        slot_index: usize,
        mut prepared: PreparedSample,
    ) -> Result<RecordedScene, FrameError> {
        #[cfg(live_shaders)]
        crate::live_shaders::recording();
        let observed = command_recording::observed();
        let preparation = Clock::start(observed);
        if self.active.id == RenderViewId::PRIMARY {
            self.refresh_capture_capacity();
        }
        prepared.sample.interface = self.sample_interface(slot_index)?;
        let start = Instant::now();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(PICTURE_ENCODERS[0]),
            });
        let slot = &mut self.active.slots[slot_index];
        let native = slot
            .target
            .three_d()
            .map(|target| {
                let view = self
                    .prepared
                    .three_d()
                    .and_then(PreparedSynthetic::pending_view)
                    .unwrap_or(&self.scene.view);
                target.reserve_native(view)
            })
            .transpose()
            .map_err(FrameError::Render)?
            .flatten();
        let mut segments = Vec::new();
        if let FrameTarget::ThreeD(target) = &mut slot.target {
            target.arm_culling_stats(
                self.active.id == RenderViewId::PRIMARY && self.admission.draw_counts_requested,
            );
        }
        let timing_requested = prepared.sample.timing_requested;
        let capture = if self.active.id == RenderViewId::PRIMARY && self.panes.is_none() {
            submitted_capture::reserve(
                &mut self.submitted_capture,
                self.generation,
                slot.target.capture_extent(),
                slot.target.capture_source(),
                timing_requested,
            )
        } else {
            None
        };
        let capture_slot = capture.as_ref().map(|(index, _)| *index);
        let timings = timing_requested.then_some(&mut slot.timing.queries);
        let readback = capture.map(|(_, readback)| readback);
        let contribution = self.contribution.as_deref_mut();
        let prepare = Clock::stop(preparation);
        command_recording::count_draws(observed);
        let scene = Clock::start(observed);
        let encoded = match (&self.prepared, &slot.target) {
            (PreparedRenderer::ThreeD(scene), FrameTarget::ThreeD(target)) => scene
                .encode_contributed(
                    &mut encoder,
                    self.generation,
                    target,
                    timings,
                    readback,
                    contribution,
                    native.as_ref(),
                    &mut segments,
                    self.active.interface.as_deref(),
                ),
            (PreparedRenderer::TwoD(scene), FrameTarget::TwoD(target)) => scene.record(
                &mut encoder,
                target,
                timings,
                readback,
                contribution,
                prepared.sample.sprites.as_mut(),
                crate::contribution::EffectTime {
                    epoch: prepared.source.epoch,
                    timeline: prepared.source.timeline,
                    tick: prepared.source.tick,
                    tick_duration: self.world.tick_duration(),
                    alpha: prepared.sample.presentation_alpha,
                    display_phase: prepared.sample.display_phase,
                    capture: false,
                },
                self.active.interface.as_deref(),
            ),
            _ => Err(RenderError::StaleTarget),
        };
        let scene = Clock::stop(scene);
        let (direct_commands, prepared_draws) = command_recording::take_draw_counts();
        if let Err(error) = encoded {
            drop(encoder);
            if let Some(index) = capture_slot
                && let Some(tap) = self.submitted_capture.as_mut()
            {
                tap.abandon(index);
            }
            let discarded = slot.discard_timing(self.generation, &mut self.timing_stats);
            self.flush_staged_uploads()?;
            discarded.map_err(|timing| FrameError::gpu("render timing discard", timing))?;
            return Err(FrameError::gpu("render encode", error));
        }
        if observed {
            prepared.sample.command_recording = Some(Box::new(CommandRecording {
                prepare,
                scene,
                #[cfg(any(target_os = "macos", target_os = "ios"))]
                native: native.as_ref().and_then(NativeFrame::take_recording),
                direct_commands,
                prepared_draws,
                ..CommandRecording::default()
            }));
        }
        if let Some(quality) = &mut prepared.sample.governor {
            let scene = self.prepared.three_d();
            quality.chart_position = scene.and_then(PreparedSynthetic::pending_chart_position);
            quality.chart_change = scene.and_then(PreparedSynthetic::pending_chart_change);
        }
        let mut capture_slot = capture_slot;
        if let Some(panes) = &self.panes {
            let pane = self
                .active
                .pane
                .ok_or(FrameError::InvalidState("missing primary pane"))?;
            let canvas = &panes.output[slot_index];
            pane.copy(&mut encoder, slot.target.pane_texture(), canvas)?;
            if let Some((index, pixels)) = submitted_capture::reserve(
                &mut self.submitted_capture,
                self.generation,
                panes.window,
                CaptureSource::Sdr,
                timing_requested,
            ) {
                pixels
                    .copy_texture(&mut encoder, canvas, None)
                    .map_err(FrameError::Render)?;
                capture_slot = Some(index);
            }
        }
        Ok(RecordedScene {
            native,
            segments,
            slot_index,
            capture_slot,
            encoder,
            prepared,
            surface_wait: std::time::Duration::ZERO,
            encode_cpu: start.elapsed(),
        })
    }
}
