//! Synchronous frame-boundary publication of an asynchronously validated sprite pipeline.
use super::{
    FrameError, FrameWorld, PreparedRenderer, RenderWorld, SceneSource, creation::CreationPhase,
};
use crate::sprite::{SpriteShaderUpdate, SpriteUpdateError};

impl From<SpriteUpdateError> for FrameError {
    fn from(error: SpriteUpdateError) -> Self {
        match error {
            SpriteUpdateError::SlotLayout => {
                Self::InvalidState("a sprite hook update must keep the prepared slots")
            }
            SpriteUpdateError::Hook(error) => Self::Scene(error.to_string()),
            SpriteUpdateError::Gpu(error) => Self::Render(crate::error::RenderError::Gpu(error)),
        }
    }
}
use std::task::Poll;

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Poll one optional 2D hook replacement between frames. Returns false
    /// while validation is pending. Keep the update and poll on the next
    /// frame. Submitted commands retain their pipeline and bind groups.
    ///
    /// # Errors
    /// Requires a sprite scene. A rejected candidate leaves every slot intact.
    pub fn apply_sprite_shader(
        &mut self,
        update: &mut SpriteShaderUpdate,
    ) -> Result<bool, FrameError> {
        let PreparedRenderer::TwoD(prepared) = &mut self.prepared else {
            return Err(FrameError::InvalidState("a sprite shader needs a 2D host"));
        };
        let _region = self
            .creations
            .region(CreationPhase::Transition, "sprite-shader");
        match prepared.apply_shader(update, &self.visual_owner) {
            Poll::Ready(result) => result.map(|()| true).map_err(FrameError::from),
            Poll::Pending => Ok(false),
        }
    }
}
