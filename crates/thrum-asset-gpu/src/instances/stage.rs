//! The renderer-facing contract for the optional instance path.
//! A prepared surface binds a resident set to the list it will follow.

use super::list::{InstancedModel, Shared};
use crate::load::resident::ResidentSet;
use std::sync::Arc;
use thrum_render::contribution::{
    CasterChanges, ContributionFrame, RayInstances, SecondaryShadowCascade, SecondaryViewFrame,
    ShadowBounds,
};

/// The pipelines that draw a list on one scene surface.
pub(crate) trait Stage: wgpu::WasmNotSend {
    /// Bind a resident set whose instanced meshes and skins start at these indices.
    fn bind(
        &self,
        materials: &crate::draw::bindings::MaterialBindings,
        site: &thrum_render::runtime::PipelineDevice,
        set: &ResidentSet,
        models: &[InstancedModel],
        shared: &Arc<Shared>,
    ) -> Box<dyn BoundInstances>;
}

/// Which camera a shaded pass draws for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Camera {
    Main { dry: bool },
    Receiver,
    Secondary(usize),
}

/// A list bound to the models of one resident set.
pub(crate) trait BoundInstances: wgpu::WasmNotSend {
    /// A bind is tentative until a frame using the set has been submitted.
    fn publish(&self, models: Arc<[usize]>, device: &thrum_render::capabilities::DeviceGeneration);
    /// Take the list as it stands and stage what this frame reads of it.
    fn upload(
        &self,
        materials: &crate::draw::bindings::MaterialBindings,
        frame: &ContributionFrame,
        views: &[SecondaryViewFrame],
    );
    fn draw(&self, camera: Camera, pass: &mut wgpu::RenderPass<'_>);
    /// Whether [`Self::draw_shaded`] draws anything.
    fn shades(&self, view: Option<usize>) -> bool;
    /// Draw the copies that wear a surface shader into the pictures that the scene lights.
    fn draw_shaded(&self, view: Option<usize>, pass: &mut wgpu::RenderPass<'_>);
    /// Draw each part of each copy that the main camera sees and that may be on the pixel.
    fn draw_picked(&self, dry: bool, picked: &mut thrum_render::pick::PickPass<'_, '_>);
    /// The box that a copy fills in the last frame.
    fn copy_bounds(&self, key: u64) -> Option<ShadowBounds>;
    /// Draw the casters of the main scene or of secondary view `index`, and count the draws.
    fn draw_shadow(
        &self,
        index: Option<usize>,
        cascade: Option<&SecondaryShadowCascade>,
        pass: &mut wgpu::RenderPass<'_>,
    ) -> usize;
    fn shadow_bounds(&self) -> Option<ShadowBounds>;
    /// Add the boxes of the copies that shade lamps and that no ray meets.
    fn casters_beyond_rays(&self, boxes: &mut Vec<ShadowBounds>);
    /// Say which copies do not cast where the last submitted frame had them.
    fn caster_changes(&self, changes: &mut CasterChanges);
    fn ray_instances(&self, instances: &mut RayInstances<'_>);
    fn submitted(&self, history_advanced: bool);
}
