//! One parked eye owns its scene and feature bindings together. Their exchanges
//! complete before the scheduler moves the corresponding submission history.

use crate::{
    contribution::{FeatureEntry, FeatureView},
    error::frame::FrameError,
    graph::{IN_FLIGHT, ViewGraphSlot},
    history::RenderViewId,
    resources::readback::CaptureSource,
    runtime::slot::FrameSlot,
    runtime_host::{renderer::PreparedRenderer, targets},
    synthetic::{SyntheticScene, ViewStorage},
};

pub(crate) struct ParkedCamera {
    scene: Option<Box<ViewStorage>>,
    features: FeatureView,
}

impl ParkedCamera {
    pub(crate) fn prepare(
        prepared: &mut PreparedRenderer,
        recipe: &SyntheticScene,
        feature: Option<&dyn FeatureEntry>,
        queue: &wgpu::Queue,
        id: RenderViewId,
        extent: [u32; 2],
        destination: targets::Destination,
        ring: &mut [ViewGraphSlot; IN_FLIGHT],
    ) -> Result<(Self, Vec<FrameSlot>), FrameError> {
        let mut camera = if let Some(scene) = prepared.three_d_mut() {
            let mut view = Box::new(scene.prepare_view(id, recipe).map_err(FrameError::Render)?);
            scene.exchange_view(&mut view).map_err(FrameError::Render)?;
            Some(view)
        } else {
            None
        };
        // Acquire camera-specific view and environment groups while
        // the new eye is mounted. Restore the first eye even on error.
        let features = match (prepared.three_d(), feature) {
            (Some(scene), Some(feature)) => feature.camera_storage(&scene.scene_surface(queue)),
            _ => Ok(FeatureView::default()),
        };
        let inputs = targets::TargetPreparation::new(prepared).shown_on(destination.pane(extent));
        if let (Some(scene), Some(state)) = (prepared.three_d_mut(), camera.as_mut()) {
            scene.exchange_view(state).map_err(FrameError::Render)?;
        }
        let targets = inputs.prepare_view(queue, extent, CaptureSource::Sdr, None, None, ring)?;
        Ok((
            Self {
                scene: camera,
                features: features?,
            },
            targets,
        ))
    }

    pub(crate) fn id(&self) -> Option<RenderViewId> {
        self.scene.as_deref().map(ViewStorage::id)
    }

    pub(crate) fn exchange(
        &mut self,
        id: RenderViewId,
        prepared: &mut PreparedRenderer,
        feature: Option<&mut (dyn FeatureEntry + 'static)>,
    ) -> Result<(), FrameError> {
        debug_assert!(self.id().is_none_or(|parked| parked == id));
        if let (Some(scene), Some(state)) = (prepared.three_d_mut(), self.scene.as_mut()) {
            scene.exchange_view(state).map_err(FrameError::Render)?;
        }
        if let Some(feature) = feature {
            feature.swap_view(&mut self.features);
        }
        Ok(())
    }
}
