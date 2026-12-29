//! Sequential cameras of one display sample. Each eye is copied before
//! the next reuses its graph. The last eye also drives presentation.

use super::{CaptureSource, IdleReadiness, PixelReadback, RenderViewId, SourceTick, StillPicture};
use super::{
    DriveReport, FrameError, FrameTarget, FrameWorld, ParkedView, PreparedRenderer, PreparedSample,
    RenderView, RenderWorld, SceneSource, SplitViews, SubmitFrame, TemporalMode, ViewDiscontinuity,
    ViewPane, preparation,
};
use std::mem::swap;

impl RenderView {
    /// Camera identity within this world.
    #[must_use]
    pub const fn id(&self) -> RenderViewId {
        self.id
    }

    /// The physical pixel extent of one pane.
    #[must_use]
    pub const fn extent(&self) -> [u32; 2] {
        match self.pane {
            Some(pane) => pane.extent,
            None => self.render_extent,
        }
    }

    /// Last frame actually submitted for this camera. Preparing or abandoning a frame does not count.
    #[must_use]
    pub const fn last_submitted_frame_id(&self) -> Option<u64> {
        self.last_submitted_frame_id
    }

    /// Would sampling a previous picture use a stale or unrelated frame?
    #[must_use]
    pub fn history_reset(&self, frame_id: u64) -> bool {
        self.temporal == TemporalMode::ThrottledSupersampled
            || self
                .last_submitted_frame_id
                .is_none_or(|last| last.wrapping_add(1) != frame_id)
    }
}

impl ViewPane {
    /// Exact partition of a window for one to four local players. Any odd
    /// pixel belongs to the right or lower neighbour.
    pub fn player([w, h]: [u32; 2], count: u8, seat: u8) -> Option<Self> {
        if seat >= count || count > 4 {
            return None;
        }
        let (x, y) = (w / 2, h / 2);
        let (origin, extent) = match (count, seat) {
            (1, _) => ([0, 0], [w, h]),
            (2, 0) if w >= h => ([0, 0], [x, h]),
            (2, 1) if w >= h => ([x, 0], [w - x, h]),
            (2, 0) => ([0, 0], [w, y]),
            (2, 1) | (3, 2) => ([0, y], [w, h - y]),
            _ => {
                let (left, width) = if seat.is_multiple_of(2) {
                    (0, x)
                } else {
                    (x, w - x)
                };
                let (top, height) = if seat < 2 { (0, y) } else { (y, h - y) };
                ([left, top], [width, height])
            }
        };
        (!extent.contains(&0)).then_some(Self { origin, extent })
    }

    pub(super) fn copy(
        self,
        encoder: &mut wgpu::CommandEncoder,
        from: &wgpu::Texture,
        canvas: &wgpu::Texture,
    ) -> Result<(), FrameError> {
        let [width, height] = self.extent;
        let [x, y] = self.origin;
        if [from.width(), from.height()] != self.extent
            || from.format() != canvas.format()
            || !from.usage().contains(wgpu::TextureUsages::COPY_SRC)
            || x.saturating_add(width) > canvas.width()
            || y.saturating_add(height) > canvas.height()
        {
            return Err(FrameError::InvalidState("incompatible pane output"));
        }
        let mut destination = canvas.as_image_copy();
        destination.origin = wgpu::Origin3d { x, y, z: 0 };
        encoder.copy_texture_to_texture(
            from.as_image_copy(),
            destination,
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }
}

impl FrameTarget {
    pub(super) fn pane_texture(&self) -> &wgpu::Texture {
        match self {
            Self::ThreeD(target) => target.output_view().texture(),
            Self::TwoD(target) => target.output().texture(),
        }
    }
}

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    pub(super) fn note_picture(&mut self, source: SourceTick) {
        let view = &mut self.active;
        let still = &mut view.still;
        if view.last_view_source != Some(source)
            || view.history_reset_pending != ViewDiscontinuity::None
            || self
                .world
                .presentation_activity()
                .is_none_or(|pose| pose.moving)
        {
            *still = StillPicture::default();
            return;
        }
        still.frames = still.frames.saturating_add(1);
        still.eye.advance(self.scene.view.picture_seconds());
        still.settled = self
            .contribution
            .as_ref()
            .is_none_or(|f| f.view_settled(still.frames))
            && match &self.prepared {
                PreparedRenderer::TwoD(_) => true,
                PreparedRenderer::ThreeD(scene) => {
                    scene.histories_settled(still.frames, &still.eye)
                }
            };
    }

    pub(super) fn idle_readiness(&self, picture_waits: bool) -> Option<IdleReadiness> {
        let view = &self.active;
        if self.numbered_frame_timing
            || self
                .submitted_capture
                .as_ref()
                .is_some_and(|tap| tap.accepting)
            || view.pick.asked.is_some()
            || view.pick.flying.is_some()
            || view.last_submitted_frame_id.is_none()
            || view.history_reset_pending != ViewDiscontinuity::None
            || self.upload_reset_pending
            || !self.world.has_current_page()
        {
            return None;
        }
        let presentation = self.world.presentation_activity()?;
        let source = self.world.source();
        let same_endpoint = view.last_view_source == Some(source) && !self.world.is_interpolating();
        let changing_shader = match &self.prepared {
            PreparedRenderer::TwoD(scene) => scene.keeps_changing(),
            PreparedRenderer::ThreeD(_) => self.scene.keeps_changing(),
        };
        let settled = view.still.settled
            && self.panes.as_ref().is_none_or(|grid| {
                grid.others.iter().all(|other| {
                    other.view.still.settled
                        && other.view.last_view_source == Some(source)
                        && other.view.history_reset_pending == ViewDiscontinuity::None
                })
            });
        Some(IdleReadiness {
            same_endpoint,
            presentation,
            changing_shader,
            settled,
            picture_waits,
            in_flight_presents: self.making_up.in_flight_presents(),
        })
    }

    pub(super) fn discard_split(&mut self) {
        if let Some(scene) = self.prepared.three_d_mut() {
            scene.retire_clusters();
        }
        self.panes = None;
        self.active.pane = None;
    }

    /// The first sampled eye has already run picture callbacks for all
    /// local players. Read the other cameras without running those again.
    pub(super) fn focus_players(
        &mut self,
        source: SourceTick,
        alpha: f32,
        here: [f32; 3],
    ) -> Result<(), FrameError> {
        let Some(scene) = self.prepared.three_d() else {
            return Ok(());
        };
        if self.active.pane.is_none() || !scene.groups_light() {
            return Ok(());
        }
        if Some(self.active.id) == RenderViewId::player(1) {
            let count = self.source.local_views();
            let window = self.active.render_extent;
            let mut eyes = [here; 4];
            for seat in 0..count {
                if seat == 1 {
                    continue;
                }
                let pane = ViewPane::player(window, count, seat)
                    .ok_or(FrameError::InvalidState("invalid camera layout"))?;
                self.source.select_view(seat);
                let frame =
                    self.source
                        .scene_view(source, alpha, pane.extent, self.visual_lighting());
                self.source.select_view(1);
                eyes[usize::from(seat)] = frame?.view.camera_position();
            }
            if let Some(scene) = self.prepared.three_d_mut() {
                scene.focus_players(&eyes[..usize::from(count)]);
            }
        }
        if let Some(scene) = self.prepared.three_d_mut() {
            scene.select_probes().map_err(FrameError::Render)?;
        }
        Ok(())
    }

    fn set_other(&mut self, other: &mut ParkedView, seat: u8) -> Result<(), FrameError> {
        if let (Some(scene), Some(state)) = (self.prepared.three_d_mut(), other.scene.as_mut()) {
            scene.exchange_view(state).map_err(FrameError::Render)?;
        }
        if let Some(feature) = self.contribution.as_mut() {
            feature.swap_view(&mut other.features);
        }
        // Interface rows are written on the same queue as each eye. Its one
        // upload arena can serve every pane, with a different CPU layout.
        swap(&mut self.active.interface, &mut other.view.interface);
        swap(&mut self.active, &mut other.view);
        self.active.render_scale = other.view.render_scale;
        self.source.select_view(seat);
        Ok(())
    }

    pub(super) fn prepare_grid(&mut self) -> Result<(), FrameError> {
        let window = self.active.render_extent;
        self.source.begin_views(window);

        let count = self.source.local_views();
        if self.panes.as_ref().map_or(count == 1, |grid| {
            grid.window == window && grid.others.len() + 1 == usize::from(count)
        }) {
            return Ok(());
        }
        let pane = |seat| {
            ViewPane::player(window, count, seat)
                .ok_or(FrameError::InvalidState("empty player viewport"))
        };
        let primary = pane(0)?;
        let mut ring = crate::graph::ViewGraphSlot::ring(self.prepared.capabilities().key());
        let mut slots = preparation::TargetPreparation::new(&self.prepared)
            .shown_on(self.destination().pane(primary.extent))
            .prepare_view(
                &self.queue,
                primary.extent,
                CaptureSource::Sdr,
                None,
                None,
                &mut ring,
            )?;
        if count == 1 {
            preparation::bind_presenter(&self.prepared, &mut slots, self.presenter.as_ref())?;
            self.discard_split();
        } else {
            let mut others = Vec::with_capacity(usize::from(count - 1));
            for seat in 1..count {
                let id =
                    RenderViewId::player(seat).ok_or(FrameError::InvalidState("unknown player"))?;
                let viewport = pane(seat)?;
                let mut camera = if let Some(scene) = self.prepared.three_d_mut() {
                    let mut view = Box::new(
                        scene
                            .prepare_view(id, &self.scene)
                            .map_err(FrameError::Render)?,
                    );
                    scene.exchange_view(&mut view).map_err(FrameError::Render)?;
                    Some(view)
                } else {
                    None
                };
                // Acquire camera-specific view and environment groups while
                // the new eye is mounted. Restore the first eye even on error.
                let features = match (self.prepared.three_d(), self.contribution.as_ref()) {
                    (Some(scene), Some(feature)) => {
                        feature.camera_storage(&scene.scene_surface(&self.queue))
                    }
                    _ => Ok(crate::contribution::FeatureView::default()),
                };
                let inputs = preparation::TargetPreparation::new(&self.prepared)
                    .shown_on(self.destination().pane(viewport.extent));
                if let (Some(scene), Some(state)) = (self.prepared.three_d_mut(), camera.as_mut()) {
                    scene.exchange_view(state).map_err(FrameError::Render)?;
                }
                let targets = inputs.prepare_view(
                    &self.queue,
                    viewport.extent,
                    CaptureSource::Sdr,
                    None,
                    None,
                    &mut ring,
                )?;
                others.push(ParkedView {
                    view: RenderView {
                        id,
                        temporal: TemporalMode::EveryFrame,
                        pane: Some(viewport),
                        render_extent: window,
                        last_submitted_frame_id: None,
                        still: StillPicture::default(),
                        history_reset_pending: ViewDiscontinuity::CameraCut,
                        submitted_view_history_epoch: 0,
                        last_view_source: None,
                        render_scale: self.active.render_scale,
                        interface: None,
                        slots: targets,
                        retired_slots: Vec::new(),
                        pick: super::pick::Desk::default(),
                    },
                    scene: camera,
                    features: features?,
                });
            }
            let format = slots[0].target.pane_texture().format();
            let output = std::array::from_fn(|_| {
                self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("local player display"),
                    size: wgpu::Extent3d {
                        width: window[0],
                        height: window[1],
                        depth_or_array_layers: 1,
                    },
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    mip_level_count: 1,
                    sample_count: 1,
                    usage: wgpu::TextureUsages::COPY_DST
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                })
            });
            if let Some(presenter) = self.presenter.as_ref() {
                for (slot, canvas) in slots.iter_mut().zip(&output) {
                    if let FrameTarget::ThreeD(target) = &mut slot.target {
                        target
                            .bind_surface_graph(&self.prepared, presenter.profile())
                            .map_err(|error| FrameError::gpu("pane presentation", error))?;
                    }
                    slot.presentation = Some(
                        presenter
                            .bind_output(
                                &self.device,
                                self.generation,
                                &canvas.create_view(&wgpu::TextureViewDescriptor::default()),
                            )
                            .map_err(|error| FrameError::gpu("pane output", error))?,
                    );
                }
            }
            self.active.pane = Some(primary);
            self.panes = Some(SplitViews {
                window,
                others,
                output,
            });
        }
        self.active
            .retired_slots
            .extend(std::mem::replace(&mut self.active.slots, slots));
        self.active.history_reset_pending = ViewDiscontinuity::CameraCut;
        Ok(())
    }

    pub(super) fn record_endpoint(
        &mut self,
        readback: bool,
    ) -> Result<(Option<PixelReadback>, wgpu::SubmissionIndex), FrameError> {
        self.require_ready()?;
        self.prepare_grid()?;
        let Some(mut grid) = self.panes.take() else {
            return self.record_one_endpoint(readback, None);
        };
        let result = self.record_grid(&mut grid, readback);
        self.panes = Some(grid);
        result
    }

    fn record_grid(
        &mut self,
        grid: &mut SplitViews,
        readback: bool,
    ) -> Result<(Option<PixelReadback>, wgpu::SubmissionIndex), FrameError> {
        let canvas = &grid.output[0];
        for (seat, other) in (1_u8..).zip(&mut grid.others) {
            self.set_other(other, seat)?;
            let result = self.record_one_endpoint(false, Some(canvas));
            self.set_other(other, 0)?;
            result?;
        }
        let (_, last) = self.record_one_endpoint(false, Some(canvas))?;
        if !readback {
            return Ok((None, last));
        }
        let row = (grid.window[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let mut pixels = PixelReadback::new(
            &self.device,
            self.generation,
            grid.window,
            CaptureSource::Sdr,
            row,
            "split-screen endpoint",
        );
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        pixels
            .copy_texture(&mut encoder, canvas, None)
            .map_err(FrameError::Render)?;
        Ok((
            Some(pixels),
            self.gate
                .capture(&self.queue, encoder)
                .map_err(FrameError::InvalidState)?,
        ))
    }

    pub(super) fn prepare_extracted(
        &mut self,
        slot: usize,
        report: &mut DriveReport,
        frame: SubmitFrame,
    ) -> Result<Option<PreparedSample>, FrameError> {
        self.prepare_grid()?;
        let mut frame = frame;
        if let Some(mut grid) = self.panes.take() {
            let result = self.render_other_views(slot, report, frame, &mut grid);
            self.panes = Some(grid);
            result?;
            frame.reused_source = true;
        }
        self.prepare_eye(slot, report, frame)
    }

    fn render_other_views(
        &mut self,
        slot: usize,
        report: &mut DriveReport,
        frame: SubmitFrame,
        grid: &mut SplitViews,
    ) -> Result<(), FrameError> {
        // The first eye applies the canonical rows for this tick. Presentation
        // changes are sampled independently in prepare_eye for every camera.
        let mut frame = frame;
        for (seat, other) in (1_u8..).zip(&mut grid.others) {
            self.set_other(other, seat)?;
            let result = self.render_pane(slot, report, frame, &grid.output[slot]);
            self.set_other(other, 0)?;
            result?;
            frame.reused_source = true;
        }
        Ok(())
    }

    fn render_pane(
        &mut self,
        slot: usize,
        report: &mut DriveReport,
        frame: SubmitFrame,
        canvas: &wgpu::Texture,
    ) -> Result<(), FrameError> {
        let Some(mut sample) = self.prepare_eye(slot, report, frame)? else {
            return Err(FrameError::InvalidState("stale player view"));
        };
        sample.sample.timing_requested = false;
        let epoch = sample.view_history_epoch;
        let mut rendered = self.encode_scene_only(slot, sample)?;
        let pane = self
            .active
            .pane
            .ok_or(FrameError::InvalidState("missing viewport"))?;
        pane.copy(
            &mut rendered.encoder,
            self.active.slots[slot].target.pane_texture(),
            canvas,
        )?;
        if !Self::submit_segments(
            &self.gate,
            &self.queue,
            rendered.segments,
            rendered.encoder,
            None,
            None,
            (0, 0),
        ) {
            report.dropped_view = true;
            self.invalidate_history();
            return Ok(());
        }
        if let Some(native) = rendered.native {
            let (completion, _) =
                native.submitted(self.generation, self.next_submission_order, false);
            self.queue
                .on_submitted_work_done(move || completion.completed());
        }
        if let PreparedRenderer::ThreeD(scene) = &mut self.prepared {
            scene.submit_mesh_rows();
            scene.commit_frame();
        }
        if let Some(feature) = &mut self.contribution {
            feature.submitted(true);
        }
        self.note_picture(frame.source);
        self.active.last_submitted_frame_id = Some(self.next_submission_order);
        self.active.last_view_source = Some(frame.source);
        self.active.submitted_view_history_epoch = epoch;
        self.active.history_reset_pending = ViewDiscontinuity::None;
        Ok(())
    }
}
