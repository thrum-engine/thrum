//! Validation and packing happen on the publishing thread, before an arena observes the row.

use crate::error::ArenaError as MeshRowError;
use crate::synthetic::{
    mesh::{SyntheticMesh, check},
    mesh_arena::ArenaLimits,
    shadow::cast_width,
};
use std::sync::Arc;

/// Validated, packed geometry, prepared before the render thread takes it.
#[derive(Clone, Debug)]
pub struct MeshRowGeometry {
    pub(super) mesh: Arc<SyntheticMesh>,
    pub(super) vertices: Arc<[u8]>,
    pub(super) indices: Arc<[u8]>,
    pub(super) bounds: [[f32; 3]; 2],
    pub(super) cast_width: f32,
}

impl MeshRowGeometry {
    /// Apply the arena's admission and pack one row on the caller's thread.
    /// `max_binding` is the most bytes one of the mesh's two arrays may take on
    /// the device: [`RenderWorld::mesh_row_binding_limit`](crate::runtime::RenderWorld::mesh_row_binding_limit).
    /// # Errors
    /// Returns a named admission error without changing any row.
    pub fn new(mesh: SyntheticMesh, max_binding: u64) -> Result<Self, MeshRowError> {
        Self::casting(mesh, max_binding, None)
    }

    /// A mesh whose [cast width](Self::cast_width) is known, as every level of
    /// detail of one shape has the same. Measuring it takes longer than all the
    /// rest.
    /// # Errors
    /// Returns a named admission error without changing any row.
    pub fn with_cast_width(
        mesh: SyntheticMesh,
        max_binding: u64,
        cast_width: f32,
    ) -> Result<Self, MeshRowError> {
        Self::casting(mesh, max_binding, Some(cast_width))
    }

    /// The width that says how far off the mesh still casts the Sun's shadow:
    /// that of the largest ball it fills or holds, on its own axes.
    pub fn cast_width(&self) -> f32 {
        self.cast_width
    }

    fn casting(
        mesh: SyntheticMesh,
        max_binding: u64,
        width: Option<f32>,
    ) -> Result<Self, MeshRowError> {
        let bounds = check(&mesh.vertices, &mesh.indices)?;
        let limits = ArenaLimits::for_binding(max_binding);
        if mesh.vertices.len() as u64 > u64::from(limits.vertices)
            || mesh.indices.len() as u64 > u64::from(limits.indices)
        {
            return Err(MeshRowError::Capacity);
        }
        let vertices = bytemuck::cast_slice(&mesh.vertices).to_vec().into();
        let indices = bytemuck::cast_slice(&mesh.indices).to_vec().into();
        Ok(Self {
            cast_width: width
                .unwrap_or_else(|| cast_width::measure(&mesh.vertices, &mesh.indices, bounds)),
            mesh: Arc::new(mesh),
            vertices,
            indices,
            bounds,
        })
    }

    /// How many vertices and indices it has.
    pub(super) fn counts(&self) -> Result<[u32; 2], MeshRowError> {
        let count = |many: usize| u32::try_from(many).map_err(|_| MeshRowError::Capacity);
        Ok([
            count(self.mesh.vertices.len())?,
            count(self.mesh.indices.len())?,
        ])
    }

    /// Geometry retained for initial preparation and device reconstruction.
    pub fn mesh(&self) -> &SyntheticMesh {
        &self.mesh
    }
}
