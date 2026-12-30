//! Bind the passes of this picture to the camera resources selected at preparation.

use super::{PreparedSynthetic, SceneContext, taau::Taau};
use crate::{
    error::RenderError,
    graph::{CompiledPass, GraphColorAttachment},
    pass_key::stages::BloomStage,
};

impl SceneContext<'_> {
    pub(super) fn stars(&mut self, compiled: &CompiledPass) -> Result<(), RenderError> {
        if !self.target.draw_stars {
            return Ok(());
        }
        let (stars, target) = self
            .prepared
            .stars
            .as_ref()
            .zip(self.target.stars.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        let images = self.target;
        let ids = self.graph_ids;
        let background = self.prepared.background;
        let exposure_side = self.exposure_side;
        let mut pass = self.recording(compiled).render(
            [
                Some(GraphColorAttachment {
                    resource: &ids.scene,
                    range: 0..1,
                    view: &images.scene_view,
                    clear: background,
                }),
                Some(GraphColorAttachment {
                    resource: &ids.motion,
                    range: 0..1,
                    view: &images.motion_view,
                    clear: wgpu::Color::BLACK,
                }),
                Some(GraphColorAttachment {
                    resource: &ids.reactive,
                    range: 0..1,
                    view: &images.reactive_view,
                    clear: wgpu::Color::BLACK,
                }),
            ],
            None,
        )?;
        images.set_drawn_viewport(&mut pass);
        stars.draw(&mut pass, target, exposure_side);
        Ok(())
    }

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
        let (Some(pipelines), Some(target)) = (&self.prepared.mounted.eye, &self.target.eye) else {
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
