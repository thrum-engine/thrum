//! Hardware instances and shader trees read the same active rows, material
//! overrides and caster masks. Each tracer still decides when to sample a pose.

use crate::{
    abi::InstanceRecord,
    features::rays::RAY_MASK_CAST_SHADOW,
    hook::Part,
    synthetic::{
        live_materials::LiveMaterials,
        mesh_arena::{MeshArena, MeshId},
        mesh_route::BucketRoute,
        mesh_rows::material::RowMaterials,
        upload::InstanceUpload,
    },
};

pub(in crate::synthetic) struct RayRows<'a> {
    pub(super) arena: &'a MeshArena,
    instances: &'a InstanceUpload,
    route: Option<&'a BucketRoute>,
    fallback: MeshId,
    materials: &'a LiveMaterials,
    row_materials: Option<&'a RowMaterials>,
}

pub(super) struct Material {
    pub(super) color: [f32; 3],
    pub(super) emission: [f32; 3],
    pub(super) lamp: bool,
}

impl<'a> RayRows<'a> {
    pub(in crate::synthetic) fn new(
        arena: &'a MeshArena,
        instances: &'a InstanceUpload,
        route: Option<&'a BucketRoute>,
        fallback: MeshId,
        materials: &'a LiveMaterials,
        row_materials: Option<&'a RowMaterials>,
    ) -> Self {
        Self {
            arena,
            instances,
            route,
            fallback,
            materials,
            row_materials,
        }
    }

    pub(super) fn count(&self) -> usize {
        self.instances.active_count() as usize
    }

    pub(super) fn active(&self) -> impl Iterator<Item = (u32, &InstanceRecord, MeshId)> {
        self.instances.active_rows().map(|(slot, row)| {
            let mesh = self
                .route
                .map_or(self.fallback, |route| route.mesh_for_slot(slot));
            (slot, row, mesh)
        })
    }

    pub(super) fn material(&self, mesh: MeshId, material: u32) -> Material {
        let base = self.materials.base_color(material);
        let (emission, lamp) = self.materials.emission(material);
        let row_mean = self
            .row_materials
            .and_then(|rows| rows.base_colour_mean(mesh))
            .unwrap_or([1.0, 1.0, 1.0]);
        let color = [
            base[0] * row_mean[0],
            base[1] * row_mean[1],
            base[2] * row_mean[2],
        ];
        Material {
            color,
            emission,
            lamp,
        }
    }

    /// What rays meet of a row that would answer to `mask`. A shadow with holes, or of a shape that moves
    /// its points, is drawn round the lamps instead of traced.
    pub(super) fn met_by_rays(&self, row: &InstanceRecord, mask: u8) -> u8 {
        let part = self.route.map(|route| route.part_of(row));
        if part == Some(Part::Shaped) {
            mask & !RAY_MASK_CAST_SHADOW
        } else {
            mask
        }
    }
}

/// The presented transform every raster reader draws, as ray instance rows.
pub(super) fn transform(row: &InstanceRecord, alpha: f32) -> [f32; 12] {
    let model = row.presented(alpha);
    std::array::from_fn(|component| model[component % 4][component / 4])
}
