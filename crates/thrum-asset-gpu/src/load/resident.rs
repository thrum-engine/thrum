//! A coherent set of resident products and the reusable products it confirms.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use thrum_animation::RigKey;
use thrum_asset::{ContentHash, Head, Profile, RemoteGeneration};

use super::gpu::{GpuMesh, GpuTexture, ResidentDetail, ResidentModel};
use super::texture::HitColours;
use crate::skin::resident::Resident as SkinResident;
use crate::{CookedStats, PlacementProducts};

/// What a scene asks of the store besides its placements. A set prepared for another demand is
/// prepared again from the same publication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Demand {
    pub(crate) font_scale: u32,
    /// The models of [`CookedConfig::instances`](crate::CookedConfig::instances) to hold, by index, in order.
    pub(crate) models: Arc<[usize]>,
}

/// Every product one publication draws.
#[derive(Clone)]
pub(crate) struct ResidentSet {
    pub(super) hit_colours: HitColours,
    pub(crate) rows: Vec<(
        ContentHash,
        thrum_render::synthetic::mesh_rows::MeshRowGeometry,
    )>,
    pub(crate) row_base_colours: Vec<Option<RowBaseColour>>,
    pub(crate) remote_generation: Option<Arc<RemoteGeneration>>,
    pub(crate) head: Head,
    pub(crate) demand: Demand,
    pub(crate) leased: Vec<(ContentHash, ContentHash, Profile, Arc<GpuTexture>)>,
    pub(crate) generation: u64,
    pub(crate) meshes: Vec<ResidentPlacement>,
    pub(crate) skins: Vec<ResidentSkin>,
    pub(crate) volume: Option<(ContentHash, Arc<GpuTexture>)>,
    pub(crate) texture_profile: Option<Profile>,
    pub(crate) volume_profile: Option<Profile>,
    pub(crate) staged_mesh_table_bytes: u64,
}

#[derive(Clone)]
pub(crate) struct ResidentSkin {
    pub(super) hashes: RigKey,
    pub(super) products: PlacementProducts,
    pub(crate) skin: Arc<SkinResident>,
    pub(crate) look: ResidentLook,
}

#[derive(Clone)]
pub(crate) struct ResidentPlacement {
    pub(super) products: PlacementProducts,
    pub(crate) mesh: Arc<GpuMesh>,
    pub(crate) look: ResidentLook,
}

/// What a resident placement wears.
#[derive(Clone)]
pub(crate) enum ResidentLook {
    /// The textures its caller named.
    Named {
        base_colour: Arc<GpuTexture>,
        /// The mean of this name's portable pixels, independent of the sampled image.
        mean: Option<[f32; 3]>,
        detail: Option<ResidentDetail>,
        occlusion: Option<ResidentDetail>,
    },
    /// The model's own materials.
    Model(ResidentModel),
}

impl ResidentLook {
    /// Every texture this look samples.
    pub(crate) fn textures(&self) -> impl Iterator<Item = &Arc<GpuTexture>> {
        let base = match self {
            Self::Named { base_colour, .. } => Some(base_colour),
            Self::Model(_) => None,
        };
        base.into_iter().chain(self.maps())
    }

    /// Every texture besides a caller's base colour.
    pub(crate) fn maps(&self) -> impl Iterator<Item = &Arc<GpuTexture>> {
        let (details, model) = match self {
            Self::Named {
                detail, occlusion, ..
            } => ([detail.as_ref(), occlusion.as_ref()], None),
            Self::Model(model) => ([None, None], Some(model)),
        };
        details
            .into_iter()
            .flatten()
            .map(|detail| &detail.texture)
            .chain(model.into_iter().flat_map(ResidentModel::textures))
    }

    fn colour_format(&self) -> wgpu::TextureFormat {
        match self {
            Self::Named { base_colour, .. } => base_colour.texture.format(),
            Self::Model(model) => model.colour_format(),
        }
    }

    /// Keep these textures for a later publication that names the same `products`.
    fn confirm(&self, products: &PlacementProducts, next: &mut Confirmed) {
        let mut keep = |hash: ContentHash, detail: &ResidentDetail| {
            next.textures.insert(hash, Arc::clone(&detail.texture));
            next.details.insert(hash, detail.clone());
        };
        match self {
            Self::Named {
                base_colour,
                detail,
                occlusion,
                ..
            } => {
                for (product, detail) in [
                    (products.detail_normal, detail),
                    (products.occlusion_texture, occlusion),
                ] {
                    if let (Some((hash, _)), Some(detail)) = (product, detail) {
                        keep(hash, detail);
                    }
                }
                next.textures
                    .insert(products.base_colour, Arc::clone(base_colour));
            }
            Self::Model(model) => {
                for (hash, map) in model.products() {
                    keep(*hash, map);
                }
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct RowBaseColour {
    pub(super) hash: ContentHash,
    pub(super) opaque: ContentHash,
    pub(crate) texture: Arc<GpuTexture>,
    pub(crate) array_view: wgpu::TextureView,
    pub(crate) mean_linear_rgb: Option<[f32; 3]>,
}

impl ResidentSet {
    /// Retain the published raster resources when switching off ray demand.
    pub(crate) fn without_ray_meshes(&self) -> Self {
        let mut set = self.clone();
        let mut raster_meshes = HashMap::new();
        for placed in &mut set.meshes {
            let mesh = &mut placed.mesh;
            if mesh.ray_mesh.is_some() {
                *mesh = Arc::clone(raster_meshes.entry(Arc::as_ptr(mesh)).or_insert_with(|| {
                    crate::device::share_device(GpuMesh {
                        ray_mesh: None,
                        ..(**mesh).clone()
                    })
                }));
            }
        }
        set
    }

    pub(crate) fn report_mesh_storage(
        &self,
        placements: &[&crate::MeshPlacement],
        stats: &mut CookedStats,
    ) {
        stats.mesh_stage_exclusions.clear();
        stats.mesh_buffer_bytes = 0;
        stats.mesh_stage_bytes = 0;
        stats.mesh_stage_vertex_streams = 0;
        #[cfg(feature = "draw-probe")]
        stats.ray_mesh_storage.clear();
        let mut counted = HashSet::new();
        for (placed, placement) in self.meshes.iter().zip(placements) {
            let mesh = &placed.mesh;
            if !counted.insert(Arc::as_ptr(mesh)) {
                continue;
            }
            #[cfg(feature = "draw-probe")]
            stats.ray_mesh_storage.push((
                placement.mesh.clone(),
                [
                    mesh.positions.usage(),
                    mesh.attributes.usage(),
                    mesh.indices.usage(),
                ],
                mesh.ray_mesh.is_some(),
            ));
            if let Some(reason) = mesh.mesh_stage_exclusion {
                stats
                    .mesh_stage_exclusions
                    .push((placement.mesh.clone(), reason));
            }
            let stage_bytes = mesh
                .mesh_stage_streams
                .iter()
                .flatten()
                .map(wgpu::Buffer::size)
                .sum::<u64>();
            stats.mesh_stage_bytes += stage_bytes;
            stats.mesh_stage_vertex_streams += [&mesh.positions, &mesh.attributes]
                .into_iter()
                .filter(|buffer| buffer.usage().contains(wgpu::BufferUsages::STORAGE))
                .count();
            stats.mesh_buffer_bytes += mesh.positions.size()
                + mesh.attributes.size()
                + mesh
                    .material_attributes
                    .as_ref()
                    .map_or(0, wgpu::Buffer::size)
                + mesh.indices.size()
                + mesh.ranges.as_ref().map_or(0, wgpu::Buffer::size)
                + mesh.bounds.as_ref().map_or(0, wgpu::Buffer::size)
                + stage_bytes;
        }
    }

    /// Every resident mesh, texture, volume and lease originated in a file mapping.
    pub(crate) fn all_mapped(&self) -> bool {
        self.meshes.iter().all(|placed| {
            placed.mesh.mapped && placed.look.textures().all(|texture| texture.mapped)
        }) && self.volume.as_ref().is_none_or(|(_, volume)| volume.mapped)
            && self.leased.iter().all(|(_, _, _, texture)| texture.mapped)
            && self
                .row_base_colours
                .iter()
                .flatten()
                .all(|binding| binding.texture.mapped)
    }

    /// Resident format of each placement's base colour, rigid then skinned, in placement order.
    pub(crate) fn base_colour_formats(&self) -> Vec<wgpu::TextureFormat> {
        let rigid = self.meshes.iter().map(|placed| &placed.look);
        let skinned = self.skins.iter().map(|skin| &skin.look);
        rigid
            .chain(skinned)
            .map(ResidentLook::colour_format)
            .collect()
    }

    /// Each entity row's base colour product and resident format, in row order.
    pub(crate) fn row_base_colour_report(&self) -> Vec<Option<(ContentHash, wgpu::TextureFormat)>> {
        self.row_base_colours
            .iter()
            .map(|binding| {
                binding
                    .as_ref()
                    .map(|binding| (binding.hash, binding.texture.texture.format()))
            })
            .collect()
    }

    /// Bytes of every distinct texture the set holds: what models wear, and what rows, sprites and
    /// fonts lease.
    pub(crate) fn texture_bytes(&self) -> u64 {
        let mut counted = HashSet::new();
        self.meshes
            .iter()
            .flat_map(|placed| placed.look.textures())
            .chain(self.skins.iter().flat_map(|skin| skin.look.textures()))
            .chain(self.leased.iter().map(|(_, _, _, texture)| texture))
            .chain(
                self.row_base_colours
                    .iter()
                    .flatten()
                    .map(|bound| &bound.texture),
            )
            .chain(self.volume.iter().map(|(_, volume)| volume))
            .filter(|texture| counted.insert(Arc::as_ptr(texture)))
            .map(|texture| texture.bytes)
            .sum()
    }

    /// Bytes of the distinct base-colour and detail textures the rigid placements sample.
    pub(crate) fn sampled_texture_bytes(&self) -> u64 {
        let mut counted = HashSet::new();
        self.meshes
            .iter()
            .flat_map(|placed| placed.look.textures())
            .filter(|texture| counted.insert(Arc::as_ptr(texture)))
            .map(|texture| texture.bytes)
            .sum()
    }

    /// Record the identity and contents of the same submitted product set.
    pub(crate) fn report_publication(
        &self,
        stats: &mut CookedStats,
        device_generation: u64,
        serial: thrum_render::device::ProductSerial,
    ) {
        if stats.drawn.is_none() {
            stats.failures_before_first_draw = stats.failures;
        }
        stats.product_serial = Some(serial);
        stats.drawn_device_generation = Some(device_generation);
        stats.drawn = Some(self.head.generation);
        stats.drawn_manifest_hash = Some(self.head.manifest);
        stats.resident_font_bytes = self
            .leased
            .iter()
            .filter(|(_, _, _, texture)| texture.font.is_some())
            .map(|(_, _, _, texture)| texture.bytes)
            .sum();

        stats.drawn_placements.clear();
        stats
            .drawn_placements
            .extend(self.meshes.iter().map(|placed| placed.products));
        stats
            .drawn_placements
            .extend(self.skins.iter().map(|placed| placed.products));
        let mut counted = HashSet::new();
        stats.resident_detail_bytes = self
            .meshes
            .iter()
            .flat_map(|placed| placed.look.maps())
            .chain(self.skins.iter().flat_map(|placed| placed.look.maps()))
            .filter(|texture| counted.insert(Arc::as_ptr(texture)))
            .map(|texture| texture.bytes)
            .sum();
    }
}

/// Resources by product hash, only for sets the render thread has confirmed resident.
#[derive(Default)]
pub(crate) struct Confirmed {
    pub(super) hit_colours: HitColours,
    pub(super) rows: HashMap<ContentHash, thrum_render::synthetic::mesh_rows::MeshRowGeometry>,
    pub(crate) head: Option<Head>,
    pub(crate) demand: Demand,
    pub(super) fonts: HashMap<ContentHash, Arc<GpuTexture>>,
    pub(super) row_base_colours: HashMap<ContentHash, RowBaseColour>,
    pub(super) meshes: HashMap<ContentHash, Arc<GpuMesh>>,
    pub(super) skins: HashMap<RigKey, Arc<SkinResident>>,
    pub(super) textures: HashMap<ContentHash, Arc<GpuTexture>>,
    pub(super) details: HashMap<ContentHash, ResidentDetail>,
}

impl Confirmed {
    /// Keep exactly the resources the newest resident set uses; older ones retire when the
    /// render thread drops its last reference after their final submission.
    pub(crate) fn for_set(set: &ResidentSet) -> Self {
        let mut next = Self {
            hit_colours: set.hit_colours.clone(),
            rows: set.rows.iter().cloned().collect(),
            head: Some(set.head),
            demand: set.demand.clone(),
            ..Self::default()
        };
        for placed in &set.meshes {
            next.meshes
                .insert(placed.products.mesh, Arc::clone(&placed.mesh));
            placed.look.confirm(&placed.products, &mut next);
        }
        if let Some((hash, volume)) = &set.volume {
            next.textures.insert(*hash, Arc::clone(volume));
        }
        for placed in &set.skins {
            next.skins
                .insert(placed.hashes.clone(), Arc::clone(&placed.skin));
            placed.look.confirm(&placed.products, &mut next);
        }
        for binding in set.row_base_colours.iter().flatten() {
            next.textures
                .insert(binding.hash, Arc::clone(&binding.texture));
            next.row_base_colours.insert(binding.hash, binding.clone());
        }
        for (hash, _, _, texture) in &set.leased {
            let cache = if texture.font.is_some() {
                &mut next.fonts
            } else {
                &mut next.textures
            };
            cache.insert(*hash, Arc::clone(texture));
        }
        next
    }
}
