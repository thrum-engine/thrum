//! Record culling, casters and material passes for each secondary view.

use super::{Bound, Pipelines};
use crate::CookedDrawPath;
use crate::material::MeshPipelines;
use thrum_render::contribution::{SecondaryShadowCascade, SecondaryViewFrame};

impl Pipelines {
    pub(crate) fn stage_views(&self, views: &[SecondaryViewFrame]) {
        if let Some(cull) = &self.secondary_cull {
            for view in views {
                self.materials.queue.write_buffer(
                    &cull.records[view.index],
                    0,
                    bytemuck::bytes_of(&view.record),
                );
            }
        }
    }

    pub(crate) fn cull_views(
        &self,
        bound: &Bound,
        pass: &mut wgpu::ComputePass<'_>,
        views: &[SecondaryViewFrame],
    ) {
        let Some(cull) = &self.secondary_cull else {
            return;
        };
        if !bound.culls_views(views) {
            return;
        }
        pass.set_pipeline(&cull.pipeline);
        for view in views {
            let [x, y, z, _] = view.record.camera;
            for mesh in bound.meshes.iter().filter(|mesh| mesh.view.auxiliary) {
                self.cull_mesh(
                    pass,
                    mesh,
                    &mesh.secondary[view.index],
                    view.record.view_proj,
                    [x, y, z],
                );
            }
        }
    }

    pub(crate) fn draw_view(
        &self,
        bound: &Bound,
        pass: &mut wgpu::RenderPass<'_>,
        index: usize,
        meshes: Option<&MeshPipelines>,
    ) {
        if bound.has_rigid_meshes() {
            pass.set_pipeline(&meshes.unwrap_or(&self.mesh).secondary[index]);
            for mesh in bound.meshes.iter().filter(|mesh| mesh.view.auxiliary) {
                if let Some(material) = mesh.look.named() {
                    mesh.bind_draw(pass, material);
                    mesh.draw(pass, mesh.secondary.get(index));
                }
            }
            bound.draw_models(
                pass,
                self.models
                    .as_ref()
                    .and_then(|models| models.secondary(index)),
                |mesh| mesh.view.auxiliary,
                |mesh| mesh.secondary.get(index),
            );
        }
        if let Some(foliage) = &self.foliage {
            let foliage_override = meshes.and_then(|m| m.foliage.as_ref());
            for batch in &bound.foliage {
                foliage.draw_secondary(batch, pass, index, foliage_override);
            }
        }
        if let Some(impostor) = &self.impostor {
            for batch in &bound.impostors {
                impostor.draw_secondary(batch, pass, index);
            }
        }
    }

    pub(crate) fn draw_view_shadow(
        &self,
        bound: &Bound,
        pass: &mut wgpu::RenderPass<'_>,
        index: usize,
        cascade: &SecondaryShadowCascade,
    ) {
        self.draw_casters(bound, pass, Some(index), Some(cascade));
        if let Some(foliage) = &self.foliage {
            for batch in &bound.foliage {
                foliage.secondary_shadow(batch, pass, index, cascade);
            }
        }
        if let Some(impostor) = &self.impostor {
            for batch in &bound.impostors {
                impostor.draw_shadow(batch, pass, Some(index), Some(cascade));
            }
        }
    }
}

impl Bound {
    pub(super) fn culls_views(&self, views: &[SecondaryViewFrame]) -> bool {
        !views.is_empty() && self.view_path() == CookedDrawPath::Indirect
    }

    pub(crate) fn view_path(&self) -> CookedDrawPath {
        if self
            .meshes
            .iter()
            .find(|mesh| mesh.view.auxiliary)
            .is_some_and(|mesh| !mesh.secondary.is_empty())
        {
            CookedDrawPath::Indirect
        } else {
            CookedDrawPath::Direct
        }
    }
}
