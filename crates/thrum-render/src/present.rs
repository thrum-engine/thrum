//! Attach a renderer-owned output to the surface pass.

pub use crate::resources::presentation::{PASS_NAME, PresentError, SurfaceProfile};
use crate::resources::presentation::{PresentationBinding, SurfacePresenter};
use crate::synthetic::OffscreenTarget;

impl SurfacePresenter {
    /// Prepare a reusable binding to a target from this device generation.
    /// # Errors
    /// Refuses a stale target or a target with a different source extent.
    pub(crate) fn bind_target(
        &self,
        device: &wgpu::Device,
        target: &OffscreenTarget,
    ) -> Result<PresentationBinding, PresentError> {
        if !target.belongs_to_device(device) {
            return Err(PresentError::StaleTarget);
        }
        self.bind_source(device, target.device_generation(), target.output_view())
    }
}
