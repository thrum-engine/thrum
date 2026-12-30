//! Detached capture of one committed scene endpoint.

use super::{
    CreationPhase, ExtractReport, FrameError, FrameWorld, RenderWorld, SceneKind, SceneSource,
    publication_source,
};
use crate::runtime_host::scene::CaptureFailure;

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    pub(super) fn record_one_endpoint(
        &mut self,
        readback: bool,
        canvas: Option<&wgpu::Texture>,
    ) -> Result<
        (
            Option<crate::resources::readback::PixelReadback>,
            wgpu::SubmissionIndex,
        ),
        FrameError,
    > {
        self.require_ready()?;
        #[cfg(live_shaders)]
        {
            self.request_history_reset(self.device_capabilities().site().shaders().install());
            self.device_capabilities().site().shaders().recording();
        }
        if self.native_provider_report().is_some() {
            return Err(FrameError::InvalidState(
                "native providers use the submitted-image tap",
            ));
        }
        let creations = self.creations.clone();
        let _region = creations.region(CreationPhase::Transition, "capture");
        if self.scene_kind() == SceneKind::TwoD {
            return self.record_sprite_endpoint(readback, canvas);
        }
        let needs_extract = self.extractor.frame().source().is_none_or(|source| {
            source.epoch != self.world.source().epoch
                || source.timeline != self.world.source().timeline
                || source.tick != self.world.source().tick
        });
        let extracted = if needs_extract {
            let snapshot = self.world.publication()?;
            let source = publication_source(&snapshot);
            if source != self.world.source() {
                return Err(FrameError::InvalidState(
                    "capture publication is not current",
                ));
            }
            let extracted = self.source.extract(&mut self.extractor, &snapshot.page);
            drop(snapshot);
            if self.extractor.frame().source() != Some(source) {
                return Err(FrameError::InvalidState(
                    "capture extraction source does not match its publication",
                ));
            }
            extracted
        } else {
            ExtractReport::default()
        };
        // A capture describes the current committed endpoint, regardless of
        // the last display sample.
        let capture_alpha = 1.0;
        self.scene
            .sample_lights::<W::Page>(&self.source, self.world.source(), capture_alpha);
        let mut frame_scene = self.source.frame(
            self.world.source(),
            capture_alpha,
            self.active.extent(),
            self.scene.lighting(),
        )?;
        self.active.mount_monitor(&mut frame_scene)?;
        self.focus_players(
            self.world.source(),
            capture_alpha,
            frame_scene.view.camera_position(),
        )?;
        let applied = self.scene.apply_columns(self.extractor.frame());
        let dropped_picture = self.sample_scene_tables(self.world.source(), capture_alpha)?;
        let mesh_reset = match self
            .prepared
            .require_3d_mut()?
            .record_mesh_rows(&self.queue)
        {
            Ok(reset) => reset,
            Err(error) => {
                self.retry_upload();
                return Err(FrameError::gpu("capture mesh row update", error));
            }
        };
        self.request_history_reset(mesh_reset);
        let projection = self.view_projection();
        let prepared = self.prepared.require_3d_mut()?;
        let cut = self
            .scene
            .select_capture(projection, &frame_scene, prepared.reconstruction());
        let uploaded = match self.scene.upload(prepared, &self.queue) {
            Ok(uploaded) => uploaded,
            Err(error) => {
                self.retry_upload();
                return Err(FrameError::gpu("capture instance update", error));
            }
        };
        let dropped = u64::try_from(
            extracted.dropped_capacity
                + extracted.dropped_duplicate
                + extracted.dropped_invalid
                + applied.dropped_invalid
                + dropped_picture
                + uploaded.dropped_invalid,
        )
        .unwrap_or(u64::MAX);
        self.dropped_capture_rows = self.dropped_capture_rows.saturating_add(dropped);
        let target = match self.scene.capture_target(
            prepared,
            &self.device,
            &self.queue,
            self.active.extent(),
            &frame_scene,
            capture_alpha,
        ) {
            Ok(target) => target,
            Err(CaptureFailure::Target(error)) => return Err(error),
            Err(CaptureFailure::View(error)) => {
                self.retry_upload();
                return Err(error);
            }
        };
        let source = self.world.source();
        prepared.set_effect_time(crate::contribution::EffectTime {
            epoch: source.epoch,
            timeline: source.timeline,
            tick: source.tick,
            tick_duration: self.world.tick_duration(),
            alpha: capture_alpha,
            display_phase: 1.0,
            capture: true,
        });
        self.update_interface(Some(self.active.extent()), None)?;
        let prepared = self.prepared.require_3d_mut()?;
        prepared.hold_probes(cut);
        // A capture shows the scene as it is now, whichever frames came before it. What it draws is
        // never committed, so the next recording draws every map whole too. It has to: the
        // contribution may take the casters of a capture for the last ones drawn.
        prepared.forget_sun_maps();
        let mut pixels = readback.then(|| target.readback(&self.device));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        prepared
            .encode_contributed(
                &mut encoder,
                self.generation,
                &target,
                None,
                pixels.as_mut(),
                self.contribution.as_deref_mut(),
                None,
                &mut Vec::new(),
                self.active.interface.as_deref(),
            )
            .map_err(|error| FrameError::gpu("capture render/readback", error))?;
        if let Some((index, camera)) = self.active.monitor {
            prepared.publish_monitor(&mut encoder, &target, index, camera)?;
        }
        if let (Some(pane), Some(output)) = (self.active.pane, canvas) {
            pane.copy(&mut encoder, target.output_view().texture(), output)?;
        }
        let submitted = self
            .gate
            .capture(&self.queue, encoder)
            .map_err(FrameError::InvalidState)?;
        prepared.submit_mesh_rows();
        if let Some(contribution) = self.contribution.as_mut() {
            contribution.submitted(false);
        }
        Ok((pixels, submitted))
    }
}
