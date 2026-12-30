//! Direct the primary-ray diagnostic to the output, and reflected radiance
//! to the scene colour that still passes through tone mapping.

#[cfg(all(feature = "creation-counters", target_os = "macos"))]
mod diagnostics;

use super::{SceneContext, raytrace::TracedView};
use crate::{
    error::RenderError,
    graph::{CompiledPass, GraphColorAttachment, ResourceId},
};

fn colour<'a>(resource: &'a ResourceId, view: &'a wgpu::TextureView) -> GraphColorAttachment<'a> {
    GraphColorAttachment {
        resource,
        range: 0..1,
        view,
        clear: wgpu::Color::BLACK,
    }
}

impl SceneContext<'_> {
    pub(super) fn traced_geometry_view(
        &mut self,
        traced: &TracedView,
        pass: &CompiledPass,
    ) -> Result<(), RenderError> {
        let scene = self.prepared;
        let target = self.target;
        let structure = scene
            .ray_structure
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        structure.draw_view(
            scene.capabilities.device(),
            traced,
            scene.view_binding(target, &target.view_bind_group),
            colour(&self.graph_ids.output, &target.view),
            self.recording(pass),
        )
    }

    pub(super) fn traced_reflection_view(
        &mut self,
        pass: &CompiledPass,
    ) -> Result<(), RenderError> {
        let scene = self.prepared;
        let target = self.target;
        let traced = scene
            .traced_reflection_view
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        traced.encode(
            self.exposure_side,
            &scene.ray_hit_radiance_group()?,
            scene.view_binding(target, &target.view_bind_group),
            colour(&self.graph_ids.pre_tone.colour, &target.display.colour),
            self.recording(pass),
        )
    }
}
