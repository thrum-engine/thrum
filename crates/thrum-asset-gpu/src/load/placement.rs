//! Resolve and stage the texture bindings of a cooked placement publication.

use super::gpu::GpuTexture;
use super::model::OpenedModel;
use super::resident::{Confirmed, ResidentLook, ResidentPlacement};
use super::texture::OpenedTexture;
use super::upload::{DetailUpload, Target};
use crate::PlacementProducts;
use crate::staging::StagingPlan;
use std::collections::HashMap;
use std::sync::Arc;
use thrum_asset::{ContentHash, MeshProduct, Profile};

pub(super) struct OpenedPlacement {
    pub(super) products: PlacementProducts,
    pub(super) mesh: Option<MeshProduct>,
    pub(super) look: OpenedLook,
}

/// What a placement wears, before upload.
pub(super) enum OpenedLook {
    /// The textures its caller named: the base colour unless it is already resident, and its mean.
    Named(Option<OpenedTexture>, Option<[f32; 3]>),
    /// The model's own materials.
    Model(OpenedModel),
}

impl OpenedPlacement {
    pub(super) fn stage_all(
        target: &Target<'_>,
        plan: &mut StagingPlan,
        placements: &[&crate::MeshPlacement],
        confirmed: &Confirmed,
        opened: Vec<Self>,
        details: &mut DetailUpload,
        textures: &mut HashMap<ContentHash, Arc<GpuTexture>>,
    ) -> Result<Vec<ResidentPlacement>, String> {
        let mut staged_meshes = HashMap::new();
        opened
            .into_iter()
            .zip(placements)
            .map(|(opened, placement)| {
                let Self {
                    products,
                    mesh,
                    look,
                } = opened;
                let mesh = if let Some(mesh) = confirmed
                    .meshes
                    .get(&products.mesh)
                    .or_else(|| staged_meshes.get(&products.mesh))
                {
                    Arc::clone(mesh)
                } else {
                    let mesh = Arc::new(mesh.ok_or("lost mesh")?);
                    let gpu = crate::device::share_device(
                        target
                            .stage_mesh(plan, &mesh)
                            .map_err(|error| error.to_string())?,
                    );
                    if gpu.ray_structure().is_some() {
                        plan.ray_mesh(Arc::clone(&gpu), &placement.mesh);
                    }
                    // A pinned publication opens each distinct mesh once, so later
                    // placements of it must reuse the staged destination.
                    if target.pinned || gpu.ray_mesh.is_some() {
                        staged_meshes.insert(products.mesh, Arc::clone(&gpu));
                    }
                    gpu
                };
                let look = match look {
                    OpenedLook::Model(model) => ResidentLook::Model(
                        model.stage(target, plan, confirmed, textures, details)?,
                    ),
                    OpenedLook::Named(texture, mean) => {
                        let base_colour = target.resident_texture(
                            plan,
                            confirmed,
                            textures,
                            products.base_colour,
                            texture,
                        )?;
                        let mut stage = |map: Option<(ContentHash, Profile)>| {
                            map.map(|(hash, _)| {
                                target.stage_detail(plan, confirmed, textures, details, hash)
                            })
                            .transpose()
                        };
                        ResidentLook::Named {
                            base_colour,
                            mean,
                            detail: stage(products.detail_normal)?,
                            occlusion: stage(products.occlusion_texture)?,
                        }
                    }
                };
                Ok(ResidentPlacement {
                    products,
                    mesh,
                    look,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
