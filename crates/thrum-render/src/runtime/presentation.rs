//! Current display headroom, including the handoff to a newly installed scene.

#[cfg(target_os = "macos")]
use super::between::FrameInterpolator;
use super::{FrameError, FrameWorld, PreparedRenderer, RenderWorld, SceneSource, SurfaceOutput};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Headroom consumed by the current display mode, with 1.0 as SDR white.
    #[must_use]
    pub fn display_headroom(&self) -> f32 {
        if self.is_edr() {
            self.display_headroom
        } else {
            1.0
        }
    }

    /// Whether the admitted generation writes an extended-linear float drawable.
    #[must_use]
    pub fn is_edr(&self) -> bool {
        self.presenter
            .as_ref()
            .is_some_and(|p| p.profile().format == wgpu::TextureFormat::Rgba16Float)
    }

    /// Publish the platform's current headroom before recording its next frame.
    pub fn set_display_headroom(&mut self, headroom: f32) {
        let headroom = if headroom.is_finite() {
            headroom.clamp(1.0, 65_504.0)
        } else {
            1.0
        };
        if self.display_headroom.to_bits() != headroom.to_bits() {
            self.prepared.initialize_display(&self.queue, headroom);
            self.display_headroom = headroom;
        }
    }

    pub(super) fn install_prepared_for_display(&mut self, prepared: PreparedRenderer) {
        prepared.initialize_display(&self.queue, self.display_headroom);
        self.discard_parked_views();
        self.prepared = prepared;
    }
}

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Whether this chip can make up a picture between two of this scene's.
    #[cfg_attr(
        not(target_os = "macos"),
        expect(clippy::unused_self, reason = "only MetalFX makes a picture up")
    )]
    #[must_use]
    pub fn can_make_up(&self) -> bool {
        #[cfg(target_os = "macos")]
        return matches!(self.prepared, PreparedRenderer::ThreeD(_))
            && FrameInterpolator::supported(&self.device);
        #[cfg(not(target_os = "macos"))]
        false
    }

    /// Whether to make up a picture between each two from now on, where the surface has more brightness than
    /// white, as a fast display of a Mac does. A frame whose report says
    /// [`made_up`](super::DriveReport::made_up) has put that one on its surface, and is itself still to be shown,
    /// by [`show_drawn`](Self::show_drawn).
    pub fn make_up(&mut self, on: bool) {
        if on != self.making_up.enabled() {
            self.making_up.set_enabled(on && self.can_make_up());
        }
    }

    /// Put the picture that the last frame drew on the surface for the refresh after the one made up.
    /// # Errors
    /// Refuses when no picture waits, the extent differs or submission permission
    /// expires. A waiting picture survives refusal for retry on the same display.
    #[cfg_attr(
        not(target_os = "macos"),
        expect(clippy::unused_self, reason = "only MetalFX makes a picture up")
    )]
    pub fn show_drawn(&mut self, surface: &SurfaceOutput<'_>) -> Result<(), FrameError> {
        #[cfg(target_os = "macos")]
        if let Some(between) = self.making_up.presenter() {
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            if between.show_drawn(&mut encoder, surface, self.active.interface.as_deref()) {
                self.gate
                    .capture(&self.queue, encoder)
                    .map_err(FrameError::InvalidState)?;
                between.submitted_drawn();
                return Ok(());
            }
        }
        let _ = surface;
        Err(FrameError::InvalidState("no drawn picture waits"))
    }

    /// Abandon a second refresh that will not be retried. The next frame shows
    /// its own picture before interpolation resumes. No effect if none waits.
    #[cfg(target_os = "macos")]
    pub fn skip_drawn(&mut self) {
        if let Some(between) = self.making_up.presenter() {
            between.skip_drawn();
        }
    }
}
