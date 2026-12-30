//! Late drawable encoding borrows a target and its own queries together.

use super::Encoding;
use crate::{
    error::{
        RenderError,
        frame::{DriveReport, SurfaceFault},
    },
    resources::presentation::{PresentError, SurfacePresenter, output::SurfaceOutput},
    runtime_host::renderer::{FrameTarget, PreparedRenderer},
};
impl SurfaceFault {
    fn from_encode(error: &RenderError) -> Self {
        match error {
            RenderError::StaleTarget | RenderError::Present(PresentError::StaleTarget) => {
                Self::StaleBinding
            }
            RenderError::Present(PresentError::Extent) => Self::ExtentMismatch,
            RenderError::Timing(error) | RenderError::Present(PresentError::Timing(error)) => {
                Self::Timing(*error)
            }
            RenderError::GraphPassMismatch
            | RenderError::Graph(_)
            | RenderError::Present(PresentError::GraphPassMismatch) => Self::Graph,
            _ => Self::Render,
        }
    }

    fn is_transient(self) -> bool {
        matches!(self, Self::StaleBinding | Self::ExtentMismatch)
    }
}

impl Encoding<'_> {
    // Validate binding and timing before opening the drawable pass. The portable
    // scene can still be submitted independently when one of those checks fails.
    pub(in crate::runtime) fn encode_surface_pass(
        self,
        prepared: &PreparedRenderer,
        interface: Option<&crate::sprite::interface::PreparedInterface>,
        presenter: Option<&SurfacePresenter>,
        surface: Option<&SurfaceOutput<'_>>,
        encoder: &mut wgpu::CommandEncoder,
        readback: bool,
        depth: bool,
        report: &mut DriveReport,
    ) -> (bool, Option<RenderError>) {
        match (presenter, self.presentation, surface) {
            (Some(presenter), Some(binding), Some(surface)) => {
                let surface = (presenter, binding, surface.view, surface.extent);
                let timings = self.timings;
                let encoded = match (prepared, self.target) {
                    (PreparedRenderer::ThreeD(scene), FrameTarget::ThreeD(target)) => scene
                        .encode_surface(
                            target, encoder, surface, timings, readback, depth, interface,
                        ),
                    (PreparedRenderer::TwoD(scene), FrameTarget::TwoD(target)) => {
                        scene.present(encoder, target, timings, readback, surface, interface)
                    }
                    _ => Err(RenderError::StaleTarget),
                };
                match encoded {
                    Ok(()) => (true, None),
                    Err(error) => {
                        let fault = SurfaceFault::from_encode(&error);
                        report.surface_fault = Some(fault);
                        (false, (!fault.is_transient()).then_some(error))
                    }
                }
            }
            (Some(_), None, Some(_)) => {
                report.surface_fault = Some(SurfaceFault::MissingBinding);
                (false, None)
            }
            _ => (false, None),
        }
    }
}
