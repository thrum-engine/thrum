//! Check the launch controls a sprite scene can accept before opening a frame.
use super::culling::CullMode;
use crate::error::frame::FrameError;

/// Requests shared launch controls may offer when selecting a 2D scene.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpriteSceneRequests {
    /// A request for temporal sampling.
    pub temporal_sampling: bool,
    /// An explicit camera culling selection.
    pub culling: Option<CullMode>,
    /// A requested reconstruction provider or explicitly disabled reconstruction.
    pub reconstruction: crate::render_config::display::Reconstruction,
    /// A requested camera chain stage, refused on 2D scenes.
    pub camera_chain: super::CameraChainRequest,
}

impl SpriteSceneRequests {
    /// Check every launch option before a world is read or a device is used.
    pub(crate) fn validate(self) -> Result<(), FrameError> {
        let Self {
            temporal_sampling,
            culling,
            reconstruction,
            camera_chain,
        } = self;
        if temporal_sampling {
            return Err(FrameError::InvalidState(
                "2D scene refuses temporal sampling",
            ));
        }
        if let Some(mode) = culling {
            return Err(FrameError::SpriteCulling(mode));
        }
        if reconstruction != crate::render_config::display::Reconstruction::Off {
            return Err(FrameError::SpriteReconstruction(reconstruction));
        }
        Self::check_camera_chain(camera_chain)
    }
    fn check_camera_chain(requested: super::CameraChainRequest) -> Result<(), FrameError> {
        if let Some(stage) = requested.first_stage() {
            Err(FrameError::SpriteCameraChain(stage))
        } else {
            Ok(())
        }
    }
}

impl super::DeviceContext {
    /// Refuse any camera chain stage on a 2D scene at preparation.
    ///
    /// # Errors
    /// Returns [`FrameError::SpriteCameraChain`] naming the stage.
    pub fn no_camera_chain(requested: super::CameraChainRequest) -> Result<(), FrameError> {
        SpriteSceneRequests::check_camera_chain(requested)
    }
}

#[cfg(test)]
mod tests {
    use super::{CullMode, FrameError, SpriteSceneRequests};
    use crate::{
        capabilities::{CameraChainRequest, CameraStage, DeviceContext},
        render_config::display::Reconstruction,
    };

    #[test]
    fn sprites_report_the_first_incompatible_launch_option_before_opening_a_device() {
        let mut requests = SpriteSceneRequests {
            temporal_sampling: true,
            culling: Some(CullMode::Direct),
            reconstruction: Reconstruction::Taau,
            camera_chain: CameraChainRequest::NONE.with_eye().with_bloom(),
        };
        assert!(matches!(
            requests.validate(),
            Err(FrameError::InvalidState(
                "2D scene refuses temporal sampling"
            ))
        ));
        requests.temporal_sampling = false;
        assert!(matches!(
            requests.validate(),
            Err(FrameError::SpriteCulling(CullMode::Direct))
        ));
        requests.culling = None;
        assert!(matches!(
            requests.validate(),
            Err(FrameError::SpriteReconstruction(Reconstruction::Taau))
        ));
        requests.reconstruction = Reconstruction::Off;
        assert!(matches!(
            requests.validate(),
            Err(FrameError::SpriteCameraChain(CameraStage::Bloom))
        ));
        requests.camera_chain = CameraChainRequest::NONE.with_eye();
        assert!(matches!(
            requests.validate(),
            Err(FrameError::SpriteCameraChain(CameraStage::Eye))
        ));
        assert!(matches!(
            DeviceContext::no_camera_chain(requests.camera_chain),
            Err(FrameError::SpriteCameraChain(CameraStage::Eye))
        ));
        assert!(SpriteSceneRequests::default().validate().is_ok());
    }
}
