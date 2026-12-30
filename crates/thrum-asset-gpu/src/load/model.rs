//! A placed model's own materials: resolve the maps its product names and hold them resident.

use std::collections::HashMap;
use std::sync::Arc;

use thrum_asset::layout::Submesh;
use thrum_asset::{AssetError, ContentHash, Ktx2, ModelMaterial, ModelMaterials, Profile};

use super::gpu::{GpuTexture, ResidentMaterial, ResidentModel};
use super::resident::Confirmed;
use super::texture::mean_linear_rgb_from_ktx;
use super::upload::{DetailUpload, Target};
use crate::staging::StagingPlan;
use thrum_asset::Products as Source;

/// The map slots of a material, in [`ModelMaterial::maps`] order, with the name a failure gives
/// each and whether it holds sRGB colour.
const SLOTS: [(&str, bool); 4] = [
    ("colour map", true),
    ("normal map", false),
    ("surface map", false),
    ("emissive map", true),
];

/// One material with its resolved maps, before upload.
struct Opened {
    material: ModelMaterial,
    maps: [Option<ContentHash>; 4],
    mean: Option<[f32; 3]>,
}

/// A model's materials and the parts that wear them, before upload.
pub(super) struct OpenedModel {
    materials: Vec<Opened>,
    parts: Vec<(Submesh, usize)>,
    /// Profile of the last map resolved, for the texture report.
    pub(super) profile: Option<Profile>,
}

impl OpenedModel {
    /// Resolve every map the model `name` wears from its own publication. `indices` and
    /// `meshlets` bound the parts, because a draw must not leave the product's arrays.
    pub(super) fn open(
        target: &Target<'_>,
        source: Source<'_>,
        name: &str,
        table: &ModelMaterials,
        submeshes: &[Submesh],
        [indices, meshlets]: [usize; 2],
        confirmed: &Confirmed,
        opened: &mut HashMap<ContentHash, Option<Ktx2>>,
    ) -> Result<Self, AssetError> {
        let mut parts = Vec::with_capacity(submeshes.len());
        for (submesh, &material) in submeshes.iter().zip(table.submeshes()) {
            let within = |offset: u32, count: u32, length: usize| {
                (offset as usize)
                    .checked_add(count as usize)
                    .is_some_and(|end| end <= length)
            };
            if !within(submesh.index_offset, submesh.index_count, indices)
                || !within(submesh.meshlet_offset, submesh.meshlet_count, meshlets)
            {
                return Err(AssetError::Malformed("submesh range"));
            }
            if submesh.index_count != 0 {
                parts.push((*submesh, material as usize));
            }
        }
        let mut profile = None;
        // The models of a level share its maps, and are called after it: `village#House`.
        let level = name.split('#').next().unwrap_or(name);
        let materials = table
            .materials()
            .iter()
            .enumerate()
            .map(|(index, material)| {
                let mut maps = [None; 4];
                let mut mean = None;
                // A material no part wears needs no maps.
                if parts.iter().any(|&(_, worn)| worn == index) {
                    for (slot, map) in material.maps().into_iter().enumerate() {
                        let Some(map) = map else { continue };
                        let own = format!("{name}{map}");
                        let shared = || format!("{level}{map}");
                        let held = source.resolve(&own, &Profile::ALL).is_some();
                        let map = if held { own } else { shared() };
                        let (role, srgb) = SLOTS[slot];
                        let (hash, resolved) =
                            target.open_map(source, role, srgb, &map, confirmed, opened)?;
                        maps[slot] = Some(hash);
                        profile = Some(resolved);
                        if slot == 0 && target.rays.colours() {
                            mean = mean_colour(source, &map);
                        }
                    }
                }
                Ok(Opened {
                    material: material.clone(),
                    maps,
                    mean,
                })
            })
            .collect::<Result<_, AssetError>>()?;
        Ok(Self {
            materials,
            parts,
            profile,
        })
    }

    pub(super) fn stage(
        self,
        target: &Target<'_>,
        plan: &mut StagingPlan,
        confirmed: &Confirmed,
        textures: &mut HashMap<ContentHash, Arc<GpuTexture>>,
        details: &mut DetailUpload,
    ) -> Result<ResidentModel, &'static str> {
        let materials = self
            .materials
            .into_iter()
            .map(|opened| {
                let mut maps = [const { None }; 4];
                for (slot, hash) in maps.iter_mut().zip(opened.maps) {
                    if let Some(hash) = hash {
                        let map = target.stage_detail(plan, confirmed, textures, details, hash)?;
                        *slot = Some((hash, map));
                    }
                }
                Ok(ResidentMaterial {
                    material: opened.material,
                    maps,
                    mean: opened.mean,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        Ok(ResidentModel {
            materials,
            parts: self.parts.into(),
        })
    }
}

/// Mean linear colour of the texture called `name`, from its uncompressed product.
fn mean_colour(source: Source<'_>, name: &str) -> Option<[f32; 3]> {
    let portable = source.resolve(name, &[Profile::Portable])?;
    let texture = Ktx2::open(source.map(&portable.product).ok()?).ok()?;
    mean_linear_rgb_from_ktx(&texture)
}
