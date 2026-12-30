//! Match each screen pass to this view's histories, bind groups and draw extent.

use super::{OffscreenTarget, PreparedSynthetic, SceneContext, SyntheticTargetInputs};
use crate::{error::RenderError, graph::CompiledPass, pass_key::stages::ScreenOcclusionStage};

impl PreparedSynthetic {
    /// Requested and prepared global illumination, with any fallback reason (LIGHTING).
    pub fn global_illumination_selection(
        &self,
    ) -> crate::capabilities::GlobalIlluminationSelection {
        self.global_illumination
    }

    /// Screen-space reflections selected by this prepared scene: what was asked
    /// and what it resolved to.
    #[must_use]
    pub fn reflections_selection(&self) -> crate::capabilities::ReflectionsSelection {
        self.reflections
    }
}

impl OffscreenTarget {
    /// All in-flight slots of one view read the same submitted history.
    pub(super) fn share_screen_history(&mut self, inputs: &SyntheticTargetInputs, first: &Self) {
        if let Some(((target, source), pipelines)) = self
            .screen_occlusion
            .as_mut()
            .zip(first.screen_occlusion.as_ref())
            .zip(inputs.screen_occlusion.as_ref())
        {
            target.share_history(source, &self.device, pipelines, &self.motion_view);
        }
        if let Some(((target, source), pipelines)) = self
            .screen_reflection
            .as_mut()
            .zip(first.screen_reflection.as_ref())
            .zip(inputs.screen_reflection.as_ref())
        {
            target.share_history(
                source,
                &self.device,
                pipelines,
                [&self.scene_view, &self.depth, &self.motion_view],
                &inputs.exposure_samples,
            );
        }
    }
}

impl SceneContext<'_> {
    pub(super) fn screen_occlusion(
        &mut self,
        stage: ScreenOcclusionStage,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let (occlusion, target) = self
            .prepared
            .mounted
            .screen_occlusion
            .as_ref()
            .zip(self.target.screen_occlusion.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        occlusion.encode(
            target,
            stage,
            1 - self.prepared.mounted.history.write_side(),
            self.exposure_side,
            self.target.drawn,
            self.recording(compiled),
        )
    }

    pub(super) fn screen_reflection_copy(
        &mut self,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let (reflections, target) = self
            .prepared
            .mounted
            .screen_reflection
            .as_ref()
            .zip(self.target.screen_reflection.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        reflections.copy(
            target,
            self.exposure_side,
            self.target.drawn,
            self.recording(compiled),
        )
    }
}
