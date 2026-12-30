//! Sequential cameras of one display sample. Each eye is copied before
//! the next reuses its graph. The last eye also drives presentation.

use super::{CaptureSource, IdleReadiness, PixelReadback, RenderViewId, SourceTick, StillPicture};
use super::{
    DriveReport, FrameError, FrameTarget, FrameWorld, ParkedView, PreparedRenderer, PreparedSample,
    RenderView, RenderWorld, SceneSource, SplitViews, SubmitFrame, TemporalMode, ViewDiscontinuity,
    ViewPane,
};
use crate::resources::readback::CaptureLayout;
use crate::runtime_host::targets;
use std::mem::swap;

// The window may retry the same submission number. Only this queue
// attempt can say whether the camera supplied a fresh picture.
#[must_use]
enum PaneSubmission {
    Submitted,
    Refused,
}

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
    // Scene edits reach even cameras parked outside this world during a
    // pane exchange. Submission refusals write only the mounted eye's flag.
    pub(super) fn invalidate_scene_history(&mut self, change: ViewDiscontinuity) {
        let revision = match change {
            ViewDiscontinuity::CameraCut => &mut self.scene_history.camera,
            ViewDiscontinuity::HistoryReset => &mut self.scene_history.picture,
            ViewDiscontinuity::None => return,
        };
        *revision = revision.wrapping_add(1);
        self.follow_scene_history();
    }

    fn follow_scene_history(&mut self) {
        let observed = self.active.observed_history;
        if observed.camera == self.scene_history.camera {
            self.request_history_reset(observed.picture != self.scene_history.picture);
        } else {
            self.active.history_reset_pending = ViewDiscontinuity::CameraCut;
        }
        // Observing a change latches a pending cut on this eye. Only a
        // successful submission may consume it, even after another exchange.
        self.active.observed_history = self.scene_history;
    }

    #[cfg(live_shaders)]
    pub(super) fn install_shaders(&mut self) {
        self.device_capabilities().site().shaders().install();
        self.follow_shader_revision();
    }

    #[cfg(live_shaders)]
    fn changed_shader_revision(&self) -> Option<u64> {
        let revision = self.device_capabilities().site().shaders().revision();
        (revision != self.shader_revision).then_some(revision)
    }

    #[cfg(live_shaders)]
    fn follow_shader_revision(&mut self) {
        if let Some(revision) = self.changed_shader_revision() {
            self.shader_revision = revision;
            self.invalidate_scene_history(ViewDiscontinuity::HistoryReset);
            if let Some(scene) = self.prepared.three_d_mut() {
                scene.invalidate_probe_light();
            }
        }
    }

    /// A detached capture can install a new product without advancing
    /// the camera. Only the accepting submission can retire the old light.
    pub(super) fn submit_features(&mut self, history_advanced: bool) {
        if let Some(feature) = &mut self.contribution
            && feature.submit_products(history_advanced).is_some()
            && let Some(scene) = self.prepared.three_d_mut()
        {
            scene.invalidate_probe_light();
        }
    }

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
        still
            .eye
            .advance(self.scene.recipe().view.picture_seconds());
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
        #[cfg(live_shaders)]
        if self.changed_shader_revision().is_some() {
            return None;
        }
        let view = &self.active;
        if self.numbered_frame_timing
            || self.captures.accepting()
            || self.monitors.as_ref().is_some_and(|bank| bank.visible)
            || self.pick.pending()
            || view.last_submitted_frame_id.is_none()
            || view.history_reset_pending != ViewDiscontinuity::None
            || self.scene.needs_upload()
            || !self.world.has_current_page()
        {
            return None;
        }
        let presentation = self.world.presentation_activity()?;
        // A loader can publish after the camera's last submission. A cached
        // yes must still agree with the feature mounted on this display.
        if view.still.settled
            && self
                .contribution
                .as_ref()
                .is_some_and(|entry| !entry.view_settled(view.still.frames))
        {
            return None;
        }
        let source = self.world.source();
        let same_endpoint = view.last_view_source == Some(source) && !self.world.is_interpolating();
        let changing_shader = match &self.prepared {
            PreparedRenderer::TwoD(scene) => scene.keeps_changing(),
            PreparedRenderer::ThreeD(_) => self.scene.recipe().keeps_changing(),
        };
        let settled = view.still.settled
            // A capture can replace a product since the last picture.
            && match &self.prepared {
                PreparedRenderer::TwoD(_) => true,
                PreparedRenderer::ThreeD(scene) => {
                    scene.indirect_light_settled() && scene.mesh_rows_settled()
                }
            }
            && self.panes.as_ref().is_none_or(|grid| {
                grid.others.iter().all(|other| {
                    other.view.still.settled
                        && other.view.observed_history == self.scene_history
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
        self.discard_parked_views();
        self.active.pane = None;
    }

    /// A feature change retires parked cameras even when the primary
    /// keeps its slots. Keep their viewport until the slots change too.
    pub(super) fn discard_parked_views(&mut self) {
        if let Some(scene) = self.prepared.three_d_mut() {
            scene.retire_clusters();
        }
        self.panes = None;
        self.monitors = None;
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
        if Some(self.active.id) == self.active.id.for_seat(1) {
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
                        .scene_view(source, alpha, pane.extent, self.scene.lighting());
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

    pub(super) fn set_other(&mut self, other: &mut ParkedView, seat: u8) -> Result<(), FrameError> {
        other.camera.exchange(
            other.view.id,
            &mut self.prepared,
            self.contribution.as_deref_mut(),
        )?;
        // Interface rows are written on the same queue as each eye. Its one
        // upload arena can serve every pane, with a different CPU layout.
        if self.active.monitor.is_none() && other.view.monitor.is_none() {
            swap(&mut self.active.interface, &mut other.view.interface);
        }
        swap(&mut self.active, &mut other.view);
        self.follow_scene_history();
        if self.active.monitor.is_some() {
            self.active.render_scale = super::RenderScale::Native;
        } else if other.view.monitor.is_none() {
            self.active.render_scale = other.view.render_scale;
        }
        self.source.select_view(seat);
        Ok(())
    }

    pub(super) fn park_view(
        &mut self,
        id: RenderViewId,
        window: [u32; 2],
        viewport: Option<ViewPane>,
        ring: &mut [crate::graph::ViewGraphSlot; super::IN_FLIGHT],
    ) -> Result<ParkedView, FrameError> {
        let extent = viewport.map_or(window, |pane| pane.extent);
        let destination = self.destination();
        let (camera, targets) = crate::runtime_host::camera::ParkedCamera::prepare(
            &mut self.prepared,
            self.scene.recipe(),
            self.contribution.as_deref(),
            &self.queue,
            id,
            extent,
            destination,
            ring,
        )?;
        Ok(ParkedView {
            view: RenderView {
                id,
                temporal: TemporalMode::EveryFrame,
                pane: viewport,
                monitor: None,
                render_extent: window,
                last_submitted_frame_id: None,
                still: StillPicture::default(),
                history_reset_pending: ViewDiscontinuity::CameraCut,
                observed_history: self.scene_history,
                submitted_view_history_epoch: 0,
                last_view_source: None,
                render_scale: self.active.render_scale,
                interface: None,
                slots: targets,
                retired_slots: Vec::new(),
            },
            camera,
        })
    }

    pub(super) fn prepare_grid(&mut self) -> Result<(), FrameError> {
        self.source.begin_views(self.active.render_extent);
        self.fit_grid(self.source.local_views())
    }

    /// Build a known layout without asking the source to begin another picture.
    pub(super) fn fit_grid(&mut self, count: u8) -> Result<(), FrameError> {
        let window = self.active.render_extent;
        let single = count == 1 && self.active.pane.is_none();
        if self.panes.as_ref().map_or(single, |grid| {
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
        let mut slots = targets::TargetPreparation::new(&self.prepared)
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
            targets::bind_presenter(&self.prepared, &mut slots, self.presenter.as_ref())?;
            self.discard_split();
        } else {
            let mut others = Vec::with_capacity(usize::from(count - 1));
            for seat in 1..count {
                let id = self
                    .active
                    .id
                    .for_seat(seat)
                    .ok_or(FrameError::InvalidState("unknown player"))?;
                let viewport = pane(seat)?;
                others.push(self.park_view(id, window, Some(viewport), &mut ring)?);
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
                            .bind_surface_graph(self.prepared.require_3d()?, presenter.profile())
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
        #[cfg(live_shaders)]
        self.install_shaders();
        self.prepare_grid()?;
        self.with_monitor(1.0, 0, |world| {
            world.record_one_endpoint(false, None)?;
            Ok(true)
        })?;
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
        let layout = CaptureLayout::for_extent(grid.window, CaptureSource::Sdr)
            .map_err(FrameError::Render)?;
        let mut pixels = PixelReadback::new(
            &self.device,
            self.generation,
            layout,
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
        // A peer can install shaders while this world holds an admitted
        // frame. Follow that installation before sampling any of its eyes.
        #[cfg(live_shaders)]
        self.follow_shader_revision();
        self.prepare_grid()?;
        let mut frame = frame;
        let economy = self
            .governor_state()
            .map_or(0, |quality| quality.level(crate::governor::GivesWay::Views));
        if self.with_monitor(frame.presentation_alpha, economy, |world| {
            Ok(matches!(
                world.render_pane(slot, report, frame, None)?,
                PaneSubmission::Submitted
            ))
        })? {
            frame.reused_source = true;
        }
        if let Some(mut grid) = self.panes.take() {
            let result = self.render_other_views(slot, report, frame, &mut grid);
            self.panes = Some(grid);
            if let PaneSubmission::Refused = result? {
                // A monitor can keep its last picture. A window needs every player.
                self.drop_window_view();
                return Ok(None);
            }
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
    ) -> Result<PaneSubmission, FrameError> {
        // The first eye applies the canonical rows for this tick. Presentation
        // changes are sampled independently in prepare_eye for every camera.
        let mut frame = frame;
        for (seat, other) in (1_u8..).zip(&mut grid.others) {
            self.set_other(other, seat)?;
            let result =
                self.render_pane(slot, report, frame, Some((&grid.output[slot], seat == 1)));
            self.set_other(other, 0)?;
            if let PaneSubmission::Refused = result? {
                return Ok(PaneSubmission::Refused);
            }
            frame.reused_source = true;
        }
        Ok(PaneSubmission::Submitted)
    }

    fn render_pane(
        &mut self,
        slot: usize,
        report: &mut DriveReport,
        frame: SubmitFrame,
        canvas: Option<(&wgpu::Texture, bool)>,
    ) -> Result<PaneSubmission, FrameError> {
        let Some(mut sample) = self.prepare_eye(slot, report, frame)? else {
            return Err(FrameError::InvalidState("stale player view"));
        };
        sample.sample.timing_requested = false;
        let epoch = sample.view_history_epoch;
        let mut rendered = self.encode_scene_only(slot, sample)?;
        let target = &self.active.slots[slot].target;
        if let Some((index, camera)) = self.active.monitor {
            let scene = self
                .prepared
                .three_d()
                .ok_or(FrameError::InvalidState("missing 3D camera"))?;
            let target = target
                .three_d()
                .ok_or(FrameError::InvalidState("missing 3D camera target"))?;
            scene.publish_monitor(&mut rendered.encoder, target, index, camera)?;
        } else {
            let pane = self
                .active
                .pane
                .ok_or(FrameError::InvalidState("missing viewport"))?;
            let (canvas, _) = canvas.ok_or(FrameError::InvalidState("missing window"))?;
            pane.copy(&mut rendered.encoder, target.pane_texture(), canvas)?;
        }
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
            self.active.history_reset_pending = ViewDiscontinuity::CameraCut;
            return Ok(PaneSubmission::Refused);
        }
        if let Some(native) = rendered.native {
            let (completion, _) =
                native.submitted(self.generation, self.next_submission_order, false);
            self.queue
                .on_submitted_work_done(move || completion.completed());
        }
        if let PreparedRenderer::ThreeD(scene) = &mut self.prepared {
            scene.submit_mesh_rows();
        }
        // Probe a local eye before committing its camera and switching its
        // scene rows to the next player. Monitors never own window pixels.
        if let Some((_, first)) = canvas {
            self.record_pick(slot, frame.source, self.next_submission_order, first);
        }
        if let PreparedRenderer::ThreeD(scene) = &mut self.prepared {
            scene.commit_frame();
        }
        self.submit_features(true);
        self.note_picture(frame.source);
        self.active.last_submitted_frame_id = Some(self.next_submission_order);
        self.active.last_view_source = Some(frame.source);
        self.active.submitted_view_history_epoch = epoch;
        self.active.history_reset_pending = ViewDiscontinuity::None;
        Ok(PaneSubmission::Submitted)
    }
}
