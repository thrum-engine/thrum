//! The first eye applies a publication. Each eye then samples its own
//! dressed rows and material table into the shared draw buffers.

use super::{FrameError, FrameWorld, RenderWorld, SceneSource, SourceTick};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    pub(super) fn sample_scene_tables(
        &mut self,
        tick: SourceTick,
        alpha: f32,
    ) -> Result<usize, FrameError> {
        self.scene.sample_picture::<W::Page>(
            &mut self.prepared,
            &self.queue,
            &self.source,
            tick,
            alpha,
            self.extractor.frame(),
        )
    }

    pub(super) fn view_projection(&self) -> super::ViewProjection {
        let cut = self.active.history_reset(self.next_submission_order)
            && self.active.last_submitted_frame_id.is_some();
        let output = if self.active.monitor.is_some() {
            self.active.extent()
        } else {
            self.active.pane.map_or_else(
                || {
                    self.presenter
                        .as_ref()
                        .map_or(self.active.render_extent, super::SurfacePresenter::extent)
                },
                |pane| pane.extent,
            )
        };
        super::ViewProjection::new(
            (!cut).then_some((
                self.active.submitted_view_history_epoch,
                self.active.history_reset_pending,
            )),
            output,
        )
    }

    pub(super) fn retry_upload(&mut self) {
        self.scene.request_upload();
        self.request_history_reset(true);
        self.active.last_view_source = None;
    }
}
