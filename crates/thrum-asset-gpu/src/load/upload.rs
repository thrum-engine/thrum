//! The device, profile and reporting destination for one staging operation.
//! The same map may be shared by named placements and models in one plan.

use std::collections::{HashMap, hash_map::Entry};
use std::sync::{Arc, Mutex};

use thrum_asset::layout::VertexAttributes;
use thrum_asset::{
    AssetError, ContentHash, Ktx2, Ktx2Format, MeshProduct, ProductKind, Products as Source,
    Profile,
};

use super::gpu::{GpuMesh, GpuTexture, REST_VERTEX_LIMIT, ResidentDetail};
use super::resident::Confirmed;
use super::texture::OpenedTexture;
use crate::mesh_upload::MeshUpload;
use crate::staging::{Bytes, Records, StagingPlan};
use crate::{CookedStats, wgpu_format};

#[derive(Default)]
pub(super) struct DetailUpload {
    pub(super) opened: HashMap<ContentHash, Option<Ktx2>>,
    staged: HashMap<ContentHash, ResidentDetail>,
}

impl DetailUpload {
    pub(super) fn with_opened(opened: HashMap<ContentHash, Option<Ktx2>>) -> Self {
        Self {
            opened,
            staged: HashMap::new(),
        }
    }
}

pub(super) struct Target<'a> {
    pub(super) device: &'a wgpu::Device,
    pub(super) choice: &'a thrum_asset::ProfileChoice,
    pub(super) stats: &'a Mutex<CookedStats>,
    pub(super) rays: crate::ray_mesh::RayDemand,
    pub(super) indirect: bool,
    pub(super) mesh_stage_limits: Option<&'a wgpu::Limits>,
    pub(super) pinned: bool,
}

impl Target<'_> {
    /// A typed refusal for a logical name no tried profile supplied. The loader's report keeps
    /// it, typed, beside the failure text.
    pub(super) fn unavailable(
        &self,
        reader: &'static str,
        name: &str,
        attempts: &[Profile],
    ) -> AssetError {
        let unavailable = thrum_asset::Unavailable {
            reader,
            name: name.to_owned(),
            attempts: attempts.to_vec(),
        };
        if let Ok(mut stats) = self.stats.lock() {
            stats.unavailable = Some(unavailable.clone());
        }
        AssetError::Unavailable(unavailable)
    }

    /// Resolve within the same publication as the mesh. Validate each distinct detail once,
    /// before scheduling any copies. A confirmed detail already passed the same checks.
    pub(super) fn open_detail(
        &self,
        source: Source<'_>,
        name: &str,
        confirmed: &Confirmed,
        opened: &mut HashMap<ContentHash, Option<Ktx2>>,
    ) -> Result<(ContentHash, Profile), AssetError> {
        self.open_map(source, "detail normal", false, name, confirmed, opened)
    }

    /// Open a 2D RGB texture with a full mip chain that fills one slot of a material, such as a
    /// detail normal, an occlusion texture or one of a model's own maps. `srgb` tells a colour
    /// from linear data.
    pub(super) fn open_map(
        &self,
        source: Source<'_>,
        role: &'static str,
        srgb: bool,
        name: &str,
        confirmed: &Confirmed,
        opened: &mut HashMap<ContentHash, Option<Ktx2>>,
    ) -> Result<(ContentHash, Profile), AssetError> {
        let entry = source
            .resolve(name, self.choice.textures())
            .ok_or_else(|| self.unavailable(role, name, self.choice.textures()))?;
        if entry.kind != ProductKind::Texture {
            return Err(AssetError::Malformed("expected a 2D texture product"));
        }
        if let Entry::Vacant(slot) = opened.entry(entry.product) {
            let product = if confirmed.details.contains_key(&entry.product) {
                None
            } else {
                let product = Ktx2::open(source.map(&entry.product)?)?;
                thrum_render::products::check_texture(self.device, &product, false, false)?;
                let base = product.levels()[0];
                let space = match product.format() {
                    Ktx2Format::Rgba8Unorm | Ktx2Format::Bc7Unorm | Ktx2Format::Astc4x4Unorm => {
                        Some(false)
                    }
                    Ktx2Format::Rgba8Srgb | Ktx2Format::Bc7Srgb | Ktx2Format::Astc4x4Srgb => {
                        Some(true)
                    }
                    _ => None,
                };
                if product.array_layers() != 0 || space != Some(srgb) {
                    return Err(AssetError::UnsupportedTexture(if srgb {
                        "a model's colour map requires an sRGB 2D texture"
                    } else {
                        "detail requires a linear RGB 2D texture"
                    }));
                }
                if product.levels().len() != (base.width.max(base.height).ilog2() + 1) as usize {
                    return Err(AssetError::UnsupportedTexture(
                        "detail requires a complete mip chain",
                    ));
                }
                Some(product)
            };
            slot.insert(product);
        }
        Ok((entry.product, entry.profile))
    }

    pub(super) fn resident_texture(
        &self,
        plan: &mut StagingPlan,
        confirmed: &Confirmed,
        staged: &mut HashMap<ContentHash, Arc<GpuTexture>>,
        hash: ContentHash,
        opened: Option<OpenedTexture>,
    ) -> Result<Arc<GpuTexture>, &'static str> {
        let texture = match staged.entry(hash) {
            Entry::Occupied(texture) => texture.into_mut(),
            Entry::Vacant(slot) => {
                slot.insert(if let Some(texture) = confirmed.textures.get(&hash) {
                    Arc::clone(texture)
                } else {
                    crate::device::share_device(
                        self.stage_texture(plan, opened.ok_or("lost texture")?),
                    )
                })
            }
        };
        Ok(Arc::clone(texture))
    }

    pub(super) fn stage_detail(
        &self,
        plan: &mut StagingPlan,
        confirmed: &Confirmed,
        textures: &mut HashMap<ContentHash, Arc<GpuTexture>>,
        details: &mut DetailUpload,
        hash: ContentHash,
    ) -> Result<ResidentDetail, &'static str> {
        if let Some(detail) = confirmed
            .details
            .get(&hash)
            .or_else(|| details.staged.get(&hash))
        {
            return Ok(detail.clone());
        }
        let opened = details
            .opened
            .get_mut(&hash)
            .and_then(Option::take)
            .map(OpenedTexture::Image);
        let texture = self.resident_texture(plan, confirmed, textures, hash, opened)?;
        let array_view = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let detail = ResidentDetail {
            texture,
            array_view,
        };
        details.staged.insert(hash, detail.clone());
        Ok(detail)
    }

    fn buffer(&self, label: &str, size: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (size as u64)
                .next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT)
                .max(16),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub(super) fn stage_mesh(
        &self,
        plan: &mut StagingPlan,
        mesh: &Arc<MeshProduct>,
    ) -> Result<GpuMesh, AssetError> {
        let tables = Arc::new(MeshUpload::new(Arc::clone(mesh))?);
        plan.mesh_table_bytes += tables.allocated_bytes() as u64;
        let part = |part| -> Arc<dyn Bytes> {
            Arc::new(MeshPart {
                mesh: Arc::clone(mesh),
                tables: Arc::clone(&tables),
                part,
            })
        };
        let (positions, attributes, indices, ranges, bounds) = (
            part(Part::Positions),
            part(Part::Attributes),
            part(Part::Indices),
            part(Part::Ranges),
            part(Part::Bounds),
        );
        let mesh_stage_exclusion = self
            .mesh_stage_limits
            .and_then(|limits| crate::mesh_stages::exclusion(mesh, limits));
        let stage_storage = self.mesh_stage_limits.is_some() && mesh_stage_exclusion.is_none();
        let meshlet_count = u32::try_from(mesh.meshlets().len()).unwrap_or(u32::MAX);
        // A main-view fallback can still draw indexed geometry whole when its indirect inputs
        // would themselves exceed the restricted device's limits.
        let indirect = self.indirect
            && self.mesh_stage_limits.is_none_or(|limits| {
                let max_binding = limits
                    .max_storage_buffer_binding_size
                    .min(limits.max_buffer_size);
                [
                    bounds.bytes().len() as u64,
                    ranges.bytes().len() as u64,
                    u64::from(meshlet_count.max(1)) * crate::records::DRAW_ARGS_BYTES,
                ]
                .into_iter()
                .all(|size| size.max(16) <= max_binding)
                    && meshlet_count.div_ceil(64) <= limits.max_compute_workgroups_per_dimension
            });
        let vertex_usage = wgpu::BufferUsages::VERTEX
            | if stage_storage {
                wgpu::BufferUsages::STORAGE
            } else {
                wgpu::BufferUsages::empty()
            };
        let mesh_stage_streams = stage_storage.then(|| {
            [
                ("cooked meshlet table", Part::MeshletTable),
                ("cooked meshlet vertices", Part::MeshletVertices),
                ("cooked meshlet triangles", Part::MeshletTriangles),
            ]
            .map(|(label, stream)| {
                let source = part(stream);
                let buffer = self.buffer(label, source.bytes().len(), wgpu::BufferUsages::STORAGE);
                plan.buffer(source, buffer.clone());
                buffer
            })
        });
        let index_count = u32::try_from(tables.indices().len()).unwrap_or(0);
        let ray_mesh = crate::ray_mesh::RayMesh::new(
            self.device,
            mesh.positions(),
            tables.indices(),
            self.rays,
        )?;
        let structure = ray_mesh.as_ref().and_then(|mesh| mesh.structure());
        let ray_usage = structure.map_or(wgpu::BufferUsages::empty(), |_| {
            wgpu::BufferUsages::BLAS_INPUT
        });
        let material_attributes = mesh.material_uvs().map(|uvs| {
            let attributes = mesh.attributes().iter().zip(uvs);
            let records: Vec<_> = attributes
                .map(|(&attributes, &uv)| VertexAttributes { uv, ..attributes })
                .collect();
            let records = Records(records);
            let buffer = self.buffer(
                "cooked material attributes",
                records.bytes().len(),
                wgpu::BufferUsages::VERTEX,
            );
            plan.buffer(Arc::new(records), buffer.clone());
            buffer
        });
        let gpu = GpuMesh {
            ray_mesh,
            mapped: mesh.is_mapped(),
            mesh_stage_streams,
            mesh_stage_exclusion,
            positions: self.buffer(
                "cooked positions",
                positions.bytes().len(),
                vertex_usage | ray_usage,
            ),
            attributes: self.buffer("cooked attributes", attributes.bytes().len(), vertex_usage),
            material_attributes,
            indices: self.buffer(
                "cooked meshlet indices",
                indices.bytes().len(),
                wgpu::BufferUsages::INDEX | ray_usage,
            ),
            ranges: indirect.then(|| {
                self.buffer(
                    "cooked meshlet ranges",
                    ranges.bytes().len(),
                    wgpu::BufferUsages::STORAGE,
                )
            }),
            bounds: (indirect || stage_storage).then(|| {
                self.buffer(
                    "cooked meshlet bounds",
                    bounds.bytes().len(),
                    wgpu::BufferUsages::STORAGE,
                )
            }),
            meshlet_count,
            index_count,
            caster_box: caster_box(mesh.positions()),
            rest_points: rest_points(mesh.positions()),
        };
        plan.buffer(positions, gpu.positions.clone());
        plan.buffer(attributes, gpu.attributes.clone());
        plan.buffer(indices, gpu.indices.clone());
        if let Some(buffer) = &gpu.ranges {
            plan.buffer(ranges, buffer.clone());
        }
        if let Some(buffer) = &gpu.bounds {
            plan.buffer(bounds, buffer.clone());
        }
        Ok(gpu)
    }

    pub(super) fn stage_texture(
        &self,
        plan: &mut StagingPlan,
        opened: OpenedTexture,
    ) -> GpuTexture {
        let (product, sheet, font) = match opened {
            OpenedTexture::Image(product) => (Arc::new(product), None, None),
            OpenedTexture::Sheet(sheet) => (Arc::new(sheet.texture().clone()), Some(sheet), None),
            OpenedTexture::Font(font, sheet) => {
                (Arc::new(sheet.texture().clone()), Some(sheet), Some(font))
            }
        };
        let base = product.levels()[0];
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cooked texture"),
            size: wgpu::Extent3d {
                width: base.width,
                height: base.height,
                depth_or_array_layers: base.depth.max(product.array_layers()),
            },
            mip_level_count: u32::try_from(product.levels().len()).unwrap_or(1),
            sample_count: 1,
            dimension: if product.is_3d() {
                wgpu::TextureDimension::D3
            } else {
                wgpu::TextureDimension::D2
            },
            format: wgpu_format(product.format()),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mapped = product.is_mapped();
        let dimension = sheet.as_ref().map(|_| wgpu::TextureViewDimension::D2Array);
        let bytes = product
            .levels()
            .iter()
            .map(|level| {
                product.format().level_bytes(
                    level.width,
                    level.height,
                    level.depth.max(product.array_layers()),
                )
            })
            .sum();
        plan.texture(product, texture.clone());
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension,
            ..Default::default()
        });
        GpuTexture {
            mapped,
            texture,
            view,
            sheet,
            font,
            bytes,
        }
    }
}

fn rest_points(positions: &[[f32; 3]]) -> Arc<[glam::Vec3]> {
    if positions.len() <= REST_VERTEX_LIMIT {
        let points: Arc<[glam::Vec3]> = positions
            .iter()
            .map(|&p| glam::Vec3::from_array(p))
            .collect();
        if points.iter().all(|point| point.is_finite()) {
            return points;
        }
    }
    caster_box(positions).map_or_else(
        || Arc::from([]),
        |(min, max)| {
            (0..8)
                .map(|corner| {
                    glam::Vec3::new(
                        if corner & 1 == 0 { min.x } else { max.x },
                        if corner & 2 == 0 { min.y } else { max.y },
                        if corner & 4 == 0 { min.z } else { max.z },
                    )
                })
                .collect()
        },
    )
}

fn caster_box(positions: &[[f32; 3]]) -> Option<(glam::Vec3, glam::Vec3)> {
    let mut min = glam::Vec3::from_array(*positions.first()?);
    let mut max = min;
    for &position in positions {
        let position = glam::Vec3::from_array(position);
        if !position.is_finite() {
            return None;
        }
        min = min.min(position);
        max = max.max(position);
    }
    Some((min, max))
}

/// Which array of a mesh a staged buffer reads.
#[derive(Clone, Copy)]
enum Part {
    Positions,
    Attributes,
    Indices,
    Ranges,
    Bounds,
    MeshletTable,
    MeshletVertices,
    MeshletTriangles,
}

/// One staged array of a mesh: the product's own bytes, or its expanded meshlet tables.
struct MeshPart {
    mesh: Arc<MeshProduct>,
    tables: Arc<MeshUpload>,
    part: Part,
}

impl Bytes for MeshPart {
    fn bytes(&self) -> &[u8] {
        match self.part {
            Part::Positions => bytemuck::cast_slice(self.mesh.positions()),
            Part::Attributes => bytemuck::cast_slice(self.mesh.attributes()),
            Part::Indices => bytemuck::cast_slice(self.tables.indices()),
            Part::Ranges => bytemuck::cast_slice(self.tables.ranges()),
            Part::Bounds => bytemuck::cast_slice(self.mesh.meshlet_bounds()),
            Part::MeshletTable => bytemuck::cast_slice(self.mesh.meshlets()),
            Part::MeshletVertices => bytemuck::cast_slice(self.mesh.meshlet_vertices()),
            Part::MeshletTriangles => self.mesh.meshlet_triangles(),
        }
    }
}
