//! Current display headroom, including the handoff to a newly installed scene.

use super::{FrameWorld, PreparedRenderer, RenderWorld, SceneSource};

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
        self.discard_split();
        self.prepared = prepared;
    }
}
