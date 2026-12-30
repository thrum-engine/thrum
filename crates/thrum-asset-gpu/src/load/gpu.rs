//! Uploaded geometry, images and bindings. These records are independent of
//! the publication reusing them and the staging rings that filled them.

use std::sync::Arc;
use thrum_asset::layout::Submesh;
use thrum_asset::{ContentHash, FontProduct, ModelMaterial, SheetProduct};

impl GpuMesh {
    pub(crate) fn ray_structure(&self) -> Option<&crate::ray_mesh::RayStructure> {
        self.ray_mesh.as_ref()?.structure()
    }

    /// The attributes a draw reads: a model wearing its `own` materials may use texture coordinates
    /// that textures named by a caller do not.
    pub(crate) fn attributes_for(&self, own: bool) -> &wgpu::Buffer {
        match &self.material_attributes {
            Some(attributes) if own => attributes,
            _ => &self.attributes,
        }
    }
}

/// A mesh resident on the GPU, with one indexed draw per meshlet.
#[derive(Clone)]
pub(crate) struct GpuMesh {
    pub(crate) ray_mesh: Option<crate::ray_mesh::RayMesh>,
    pub(crate) mapped: bool,
    pub(crate) positions: wgpu::Buffer,
    pub(crate) attributes: wgpu::Buffer,
    /// The attributes a placement of the model's own materials draws with, when their texture
    /// coordinates are not those in `attributes`.
    pub(crate) material_attributes: Option<wgpu::Buffer>,
    /// Meshlet triangles expanded to global vertex indices, meshlet after meshlet.
    pub(crate) indices: wgpu::Buffer,
    /// Per meshlet: first index and index count.
    pub(crate) ranges: Option<wgpu::Buffer>,
    /// Per meshlet culling bounds.
    pub(crate) bounds: Option<wgpu::Buffer>,
    pub(crate) mesh_stage_streams: Option<[wgpu::Buffer; 3]>,
    pub(crate) mesh_stage_exclusion: Option<&'static str>,
    pub(crate) meshlet_count: u32,
    pub(crate) index_count: u32,
    pub(crate) caster_box: Option<(glam::Vec3, glam::Vec3)>,
    /// Points whose lowest one, once placed, is the mesh's lowest point: every vertex of a
    /// mesh of at most [`REST_VERTEX_LIMIT`] vertices, else the corners of `caster_box`.
    pub(crate) rest_points: Arc<[glam::Vec3]>,
}

/// Meshes up to this many vertices keep a CPU copy of their positions (at most 768 KiB) so a
/// resting placement touches the ground exactly; larger ones rest on their bounding box, which
/// can leave a turned mesh slightly above the ground.
pub(crate) const REST_VERTEX_LIMIT: usize = 65_536;

/// A sampled 2D texture or 3D volume.
pub(crate) struct GpuTexture {
    pub(crate) mapped: bool,
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) sheet: Option<Arc<SheetProduct>>,
    pub(crate) font: Option<Arc<FontProduct>>,
    pub(crate) bytes: u64,
}

#[derive(Clone)]
pub(crate) struct ResidentDetail {
    pub(crate) texture: Arc<GpuTexture>,
    pub(crate) array_view: wgpu::TextureView,
}

/// One material with its maps on the GPU.
#[derive(Clone)]
pub(crate) struct ResidentMaterial {
    pub(crate) material: ModelMaterial,
    pub(super) maps: [Option<(ContentHash, ResidentDetail)>; 4],
    /// Mean linear colour of the base-colour map, for rays that hit the model.
    pub(crate) mean: Option<[f32; 3]>,
}

impl ResidentMaterial {
    /// Colour, normal, surface and emissive maps.
    pub(crate) fn maps(&self) -> [Option<&ResidentDetail>; 4] {
        self.maps
            .each_ref()
            .map(|map| map.as_ref().map(|(_, detail)| detail))
    }
}

/// A model's own materials, resident, and the parts that wear them.
#[derive(Clone)]
pub(crate) struct ResidentModel {
    pub(crate) materials: Arc<[ResidentMaterial]>,
    /// Each drawn index and meshlet range with its material.
    pub(crate) parts: Arc<[(Submesh, usize)]>,
}

impl ResidentModel {
    /// Every map by product, once for each material that wears it.
    pub(crate) fn products(&self) -> impl Iterator<Item = &(ContentHash, ResidentDetail)> {
        self.materials
            .iter()
            .flat_map(|material| material.maps.iter().flatten())
    }

    pub(crate) fn textures(&self) -> impl Iterator<Item = &Arc<GpuTexture>> {
        self.products().map(|(_, detail)| &detail.texture)
    }

    /// The format of the first base-colour map, or of the neutral texel without one.
    pub(crate) fn colour_format(&self) -> wgpu::TextureFormat {
        self.materials
            .iter()
            .find_map(|material| material.maps()[0])
            .map_or(wgpu::TextureFormat::Rgba8Unorm, |map| {
                map.texture.texture.format()
            })
    }
}
