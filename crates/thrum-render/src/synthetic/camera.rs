//! Bind the passes of this picture to the camera resources selected at preparation.

use super::{PreparedSynthetic, SceneContext, taau::Taau};
use crate::{error::RenderError, graph::CompiledPass, pass_key::stages::BloomStage};

impl SceneContext<'_> {
    pub(super) fn camera_bloom(
        &mut self,
        stage: BloomStage,
        pass: &CompiledPass,
    ) -> Result<(), RenderError> {
        let pipelines = self
            .prepared
            .bloom
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let target = self
            .target
            .bloom
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let resources = self
            .graph_ids
            .bloom
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        target.encode(pipelines, resources, stage, self.recording(pass))
    }

    pub(super) fn camera_eye(&mut self, pass: &CompiledPass) -> Result<(), RenderError> {
        let (Some(pipelines), Some(target)) = (&self.prepared.eye, &self.target.eye) else {
            return Err(RenderError::GraphPassMismatch);
        };
        target.encode(pipelines, self.exposure_side, self.recording(pass))
    }

    pub(super) fn temporal(
        &mut self,
        pass: &CompiledPass,
        witness: bool,
    ) -> Result<(), RenderError> {
        self.target.temporal.encode(
            &self.prepared.temporal,
            &self.graph_ids.temporal,
            self.exposure_side,
            witness,
            self.recording(pass),
        )
    }
}

impl PreparedSynthetic {
    /// The provider actually prepared for this scene generation.
    pub fn reconstruction(&self) -> super::Reconstruction {
        self.taau
            .as_ref()
            .map_or(super::Reconstruction::Off, Taau::selection)
    }
}

impl SceneContext<'_> {
    pub(super) fn taau(&mut self, compiled: &CompiledPass) -> Result<(), RenderError> {
        let taau = self
            .prepared
            .taau
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let target = self
            .target
            .taau
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        #[cfg(feature = "creation-counters")]
        self.target.record_border_witness(self.encoder);
        target.encode(
            taau,
            self.target.drawn,
            self.target.extent(),
            self.exposure_side,
            self.recording(compiled),
        )
    }
}
