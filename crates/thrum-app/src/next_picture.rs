//! A one-shot observer of the T2 submitted-output tap.
use thrum_render::{
    runtime::{CaptureLimits, FrameError, FrameWorld, RenderWorld, SceneSource, SubmittedImage},
    synthetic::CaptureSource,
};

pub(crate) type Reply = (u64, Result<SubmittedImage, FrameError>);

#[derive(Default)]
/// One outstanding observer of submitted display pixels.
pub struct NextPicture {
    seen: Option<u64>,
    active: Option<u64>,
}

impl NextPicture {
    /// Answer the previous request, then arm the next one before this picture.
    pub fn service<G: crate::Game>(
        &mut self,
        host: &mut RenderWorld<G::World, G::Scene>,
        game: &mut G,
    ) {
        if let Some((id, result)) = self.collect(host) {
            game.observe_picture(id, result);
        }
        if let Some((id, result)) = self.arm(host, game.picture_request()) {
            game.observe_picture(id, result);
        }
    }

    pub(crate) fn arm<W: FrameWorld, V: SceneSource<W::Page>>(
        &mut self,
        host: &mut RenderWorld<W, V>,
        request: Option<u64>,
    ) -> Option<Reply> {
        let id = request?;
        if self.seen == Some(id) {
            return None;
        }
        self.seen = Some(id);
        if self.active.take().is_some() {
            host.disable_submitted_capture();
        }
        let limits = CaptureLimits {
            staging_slots: 1,
            cpu_buffers: 1,
            ..CaptureLimits::default()
        };
        match host.enable_submitted_capture_from(id, limits, CaptureSource::Sdr) {
            Ok(()) => {
                self.active = Some(id);
                None
            }
            Err(error) => Some((id, Err(error))),
        }
    }

    pub(crate) fn collect<W: FrameWorld, V: SceneSource<W::Page>>(
        &mut self,
        host: &mut RenderWorld<W, V>,
    ) -> Option<Reply> {
        let id = self.active?;
        let image = match host.try_submitted_image() {
            Ok(Some(image)) => Ok(image),
            Ok(None) => return None,
            Err(error) => Err(error),
        };
        host.disable_submitted_capture();
        self.active = None;
        Some((id, image))
    }
}
