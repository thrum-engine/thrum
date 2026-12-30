//! Project a prepared picture into the two ray providers. A shader tree
//! samples the last tick. The hardware structure follows the presented pose.

use super::{
    PreparedSynthetic,
    mesh_arena::MeshId,
    raytrace::{Presentation, Readers, SceneStructure, rows::RayRows},
};
use crate::{error::RenderError, features::entry::FeatureEntry};

impl PreparedSynthetic {
    fn ray_rows(&self, fallback: MeshId) -> RayRows<'_> {
        RayRows::new(
            &self.mesh_arena,
            &self.instance_upload,
            self.bucket_route.as_ref(),
            fallback,
            &self.live_materials,
            self.row_materials.as_ref(),
        )
    }

    fn structure(&self) -> Result<&SceneStructure, RenderError> {
        self.ray_structure
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)
    }

    pub(super) fn record_ray_tree(
        &self,
        contribution: Option<&dyn FeatureEntry>,
    ) -> Result<(), RenderError> {
        let (tree, hits) = self
            .ray_tree
            .as_ref()
            .zip(self.hit_radiance.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        let view = self
            .mounted
            .pending_view
            .as_ref()
            .unwrap_or(&self.mounted.view_sample);
        tree.record(
            self.capabilities.device(),
            &self.queue,
            &self.ray_rows(MeshId::CUBE),
            view.view_proj_columns(),
            hits,
            contribution,
        )
    }

    pub(super) fn record_ray_structure(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        contribution: Option<&dyn FeatureEntry>,
    ) -> Result<(), RenderError> {
        let view = self
            .mounted
            .pending_view
            .as_ref()
            .unwrap_or(&self.mounted.view_sample);
        self.structure()?.record(
            encoder,
            self.capabilities.device(),
            &self.queue,
            &self.ray_rows(MeshId::cube_for(view.projection())),
            self.row_updates.as_ref(),
            &Presentation {
                alpha: self.mounted.history.presentation_alpha(),
                key: self.mounted.history.key(),
                caster_boxes: self.caster_boxes.as_deref(),
            },
            &Readers {
                sun: self
                    .mounted
                    .soft_sun
                    .as_ref()
                    .map(super::raytrace::soft::SoftSun::pipelines),
                ambient: self
                    .mounted
                    .ambient
                    .as_ref()
                    .map(super::raytrace::ambient::Ambient::pipelines),
                lamps: self.lamp_shadows.as_ref(),
                hits: self
                    .hit_radiance
                    .as_ref()
                    .map(|hits| (hits, view.view_proj_columns())),
            },
            contribution,
        )
    }

    pub(super) fn ray_hit_radiance_group(&self) -> Result<wgpu::BindGroup, RenderError> {
        if let Some(tree) = &self.ray_tree {
            return tree.group().ok_or(RenderError::GraphPassMismatch);
        }
        self.structure()?.hit_group()
    }

    pub(super) fn ambient_structure_group(&self) -> Result<wgpu::BindGroup, RenderError> {
        self.structure()?.ambient_group()
    }

    pub(super) fn lamp_structure_group(&self) -> Result<wgpu::BindGroup, RenderError> {
        self.structure()?.lamp_group()
    }

    pub(super) fn soft_structure_group(&self) -> Result<wgpu::BindGroup, RenderError> {
        let sun = self
            .mounted
            .soft_sun
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        self.structure()?
            .soft_group(self.capabilities.device(), sun.pipelines())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn retained_ray_meshes(&self) -> Option<super::raytrace::RetainedRayMeshes> {
        Some(
            self.ray_structure
                .as_ref()?
                .retained_meshes(&self.mesh_arena),
        )
    }
}
