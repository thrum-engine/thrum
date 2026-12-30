//! Select the prepared image for the readback pass of this scene.

use super::{OffscreenTarget, RenderError};
use crate::resources::{
    native::NativeFrame,
    readback::{CaptureSource, PixelReadback},
};

impl OffscreenTarget {
    pub(super) fn check_readback(&self, readback: &PixelReadback) -> Result<(), RenderError> {
        readback.check(self.generation, self.plan.capture_layout)
    }

    pub(super) fn copy_into(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        readback: &mut PixelReadback,
        exposure: Option<&wgpu::Buffer>,
        native: Option<&NativeFrame>,
    ) -> Result<(), RenderError> {
        let texture = match self.capture_source() {
            CaptureSource::Sdr => self
                .textures
                .texture(&self.plan.ids.output)
                .ok_or(RenderError::GraphPassMismatch)?,
            CaptureSource::Edr => return Err(RenderError::GraphPassMismatch),
            CaptureSource::SceneLinear => self
                .textures
                .texture(&self.plan.ids.scene)
                .ok_or(RenderError::GraphPassMismatch)?,
            CaptureSource::NativeOutput => self
                .native
                .as_ref()
                .ok_or(RenderError::GraphPassMismatch)?
                .output(),
            CaptureSource::NativeHistory => native
                .and_then(NativeFrame::history)
                .ok_or(RenderError::GraphPassMismatch)?,
        };
        readback.copy_texture(encoder, texture, exposure)
    }
}

#[cfg(test)]
mod tests;
