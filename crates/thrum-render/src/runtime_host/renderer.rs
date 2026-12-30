//! Type-checked scene dispatch. Only a selected 3D scene has culling,
//! render histories or a depth attachment. Both kinds can be displayed,
//! captured or retired by the same frame owner.

#[cfg(not(target_arch = "wasm32"))]
use crate::capabilities::RayStructureSelection;
use crate::{
    capabilities::DeviceContext,
    error::frame::FrameError,
    resources::{
        presentation::{PresentationBinding, SurfacePresenter},
        readback::CaptureSource,
    },
    solid::Solid,
    sprite::{PreparedSprites, SpriteTarget},
    synthetic::{OffscreenTarget, PreparedSynthetic},
};

pub(crate) enum PreparedRenderer {
    ThreeD(Solid<PreparedSynthetic>),
    TwoD(Box<PreparedSprites>),
}

#[cfg(not(target_arch = "wasm32"))]
impl PreparedRenderer {
    pub(crate) fn traces(&self) -> bool {
        self.three_d()
            .is_some_and(|scene| scene.ray_structure_selection() == RayStructureSelection::Enabled)
    }
}

impl PreparedRenderer {
    pub(crate) fn require_3d(&self) -> Result<&PreparedSynthetic, FrameError> {
        self.three_d()
            .ok_or(FrameError::InvalidState("expected a 3D scene"))
    }

    pub(crate) fn require_3d_mut(&mut self) -> Result<&mut PreparedSynthetic, FrameError> {
        self.three_d_mut()
            .ok_or(FrameError::InvalidState("expected a 3D scene"))
    }

    pub(crate) fn three_d_mut(&mut self) -> Option<&mut PreparedSynthetic> {
        match self {
            Self::ThreeD(scene) => Some(scene),
            Self::TwoD(_) => None,
        }
    }

    /// Only a 3D scene has an exposure sample to copy with an EDR drawable.
    pub(crate) fn exposure_sample(&self) -> Option<&wgpu::Buffer> {
        self.three_d()
            .map(PreparedSynthetic::pending_exposure_sample)
    }

    pub(crate) fn has_monitors(&self) -> bool {
        self.three_d().is_some_and(PreparedSynthetic::has_monitors)
    }

    pub(crate) fn three_d(&self) -> Option<&PreparedSynthetic> {
        match self {
            Self::ThreeD(scene) => Some(scene),
            Self::TwoD(_) => None,
        }
    }

    pub(crate) fn capabilities(&self) -> &DeviceContext {
        match self {
            Self::ThreeD(scene) => scene.capabilities(),
            Self::TwoD(scene) => &scene.capabilities,
        }
    }

    // Timed passes of a 2D scene's slot; zero for a 3D scene, whose slots
    // count their targets' compiled graphs.
    pub(crate) fn sprite_pass_count(&self) -> u32 {
        match self {
            Self::ThreeD(_) => 0,
            Self::TwoD(scene) => {
                2 + u32::from(scene.interface_inputs.is_some())
                    + u32::from(scene.is_lit())
                    + u32::from(scene.contribution_passes.compute)
                    + u32::try_from(scene.effects.passes.len()).unwrap_or(u32::MAX - 3)
            }
        }
    }
}

pub(crate) enum FrameTarget {
    ThreeD(Solid<OffscreenTarget>),
    TwoD(Box<SpriteTarget>),
}

impl FrameTarget {
    pub(crate) fn reserve_native(
        &self,
        prepared: &PreparedRenderer,
        fallback: &crate::synthetic::SyntheticView,
    ) -> Result<Option<crate::resources::native::NativeFrame>, FrameError> {
        let Some(target) = self.three_d() else {
            return Ok(None);
        };
        let view = prepared
            .three_d()
            .and_then(PreparedSynthetic::pending_view)
            .unwrap_or(fallback);
        target.reserve_native(view).map_err(FrameError::Render)
    }

    pub(crate) fn bind_presenter(
        &mut self,
        prepared: &PreparedRenderer,
        presenter: Option<&SurfacePresenter>,
    ) -> Result<Option<PresentationBinding>, FrameError> {
        let device = prepared.capabilities().device();
        match (prepared, self) {
            (PreparedRenderer::TwoD(_), Self::TwoD(target)) => presenter
                .map(|presenter| {
                    presenter.bind_output(
                        device,
                        prepared.capabilities().generation(),
                        target.output(),
                    )
                })
                .transpose()
                .map_err(|error| FrameError::gpu("sprite surface binding", error)),
            (PreparedRenderer::ThreeD(scene), Self::ThreeD(target)) => {
                let Some(presenter) = presenter else {
                    return Ok(None);
                };
                target
                    .bind_surface_graph(scene, presenter.profile())
                    .map_err(|error| FrameError::gpu("merged surface graph", error))?;
                presenter
                    .bind_target(device, target)
                    .map(Some)
                    .map_err(|error| FrameError::gpu("replacement surface binding", error))
            }
            _ => Err(FrameError::InvalidState(
                "scene and display target have different kinds",
            )),
        }
    }

    pub(crate) fn draws(&self) -> &crate::device::draws::DrawCounts {
        match self {
            Self::TwoD(target) => &target.draws,
            Self::ThreeD(target) => &target.draws,
        }
    }

    pub(crate) fn take_culling_counts_if_3d(&mut self) -> Option<crate::visibility::CullingCounts> {
        match self {
            Self::ThreeD(target) => target.take_culling_counts(),
            Self::TwoD(_) => None,
        }
    }

    pub(crate) fn three_d(&self) -> Option<&OffscreenTarget> {
        match self {
            Self::ThreeD(target) => Some(target),
            Self::TwoD(_) => None,
        }
    }

    pub(crate) fn require_3d(&self) -> Result<&OffscreenTarget, FrameError> {
        self.three_d()
            .ok_or(FrameError::InvalidState("expected a 3D target"))
    }

    pub(crate) fn require_3d_mut(&mut self) -> Result<&mut OffscreenTarget, FrameError> {
        match self {
            Self::ThreeD(target) => Ok(target),
            Self::TwoD(_) => Err(FrameError::InvalidState("expected a 3D target")),
        }
    }

    pub(crate) fn capture_source(&self) -> CaptureSource {
        match self {
            Self::ThreeD(target) => target.capture_source(),
            Self::TwoD(target) => target.capture_source(),
        }
    }

    pub(crate) fn capture_extent(&self) -> [u32; 2] {
        match self {
            Self::ThreeD(target) => target.capture_extent(),
            Self::TwoD(target) => target.extent,
        }
    }

    pub(crate) fn readback(
        &self,
        device: &wgpu::Device,
    ) -> crate::resources::readback::PixelReadback {
        match self {
            Self::ThreeD(target) => target.readback(device),
            Self::TwoD(target) => target.readback(device),
        }
    }

    pub(crate) fn copies_depth(&self) -> bool {
        self.three_d()
            .is_some_and(|target| target.forward_observation_selection().depth)
    }

    pub(crate) fn storage_report(&self) -> String {
        match self {
            Self::ThreeD(target) => target.storage_report(),
            Self::TwoD(target) => target.storage_report(),
        }
    }
}

impl PreparedRenderer {
    pub(crate) fn initialize_display(&self, queue: &wgpu::Queue, headroom: f32) {
        // The platform record can change while a replacement is preparing.
        // Initialize its new uniform from the render owner's latest value.
        match self {
            Self::ThreeD(scene) => scene.write_display_headroom(queue, headroom),
            Self::TwoD(scene) => scene.write_display_headroom(queue, headroom),
        }
    }
}
