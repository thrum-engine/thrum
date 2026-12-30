//! Acquire the running scene's device and presenter once. A failed
//! preparation leaves the active frame ring and contribution untouched.

use super::{
    CreationPhase, ExtractReport, FrameError, FrameWorld, PreparedRenderer, RenderExtractor,
    RenderWorld, SceneSource, ViewDiscontinuity,
};
use crate::runtime_host::{
    prepare::PreparedScene,
    scene::{ReplacementInputs, SceneState},
};
use std::sync::Arc;

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    pub(crate) fn begin_replacement(&self) -> Result<ReplacementInputs<'_>, FrameError> {
        let PreparedRenderer::ThreeD(current) = &self.prepared else {
            return Err(FrameError::InvalidState(
                "replace_scene requires a 3D scene host",
            ));
        };
        let capabilities = current.capabilities().clone();
        let exposure = current.fallback_exposure();
        let region = self
            .creations
            .region(CreationPhase::Recovery, "scene-replace");
        Ok(ReplacementInputs::new(
            capabilities,
            &self.queue,
            self.active.render_extent,
            exposure,
            self.presenter.as_ref(),
            region,
        ))
    }

    pub(crate) fn install_replacement(
        &mut self,
        scene: SceneState,
        gpu: PreparedScene,
        prepared_interface: Option<Box<crate::sprite::interface::PreparedInterface>>,
    ) {
        self.active
            .retired_slots
            .extend(std::mem::replace(&mut self.active.slots, gpu.slots));
        self.discard_split();
        self.prepared = gpu.prepared;
        self.active.interface = prepared_interface;
        self.contribution = None;
        self.contribution_error = None;
        self.ray_refusal = None;
        let capacity = scene.recipe().instances.len();
        self.scene.replace(scene);
        self.extractor = RenderExtractor::new(capacity, capacity);
        self.last_extracted = ExtractReport::default();
        self.active.last_view_source = None;
        self.active.history_reset_pending = ViewDiscontinuity::CameraCut;
        self.visual_owner = Arc::new(());
        self.resize_drawable_capture();
        if let Some(governor) = &mut self.governor {
            governor.refresh();
        }
    }
}
