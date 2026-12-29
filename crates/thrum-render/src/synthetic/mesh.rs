//! One authored triangle list and its admission rules, shared by preparation and live edits.

use crate::error::ArenaError;

/// One mesh vertex in local space, packed as the 48 bytes the camera and
/// Sun caster shaders fetch.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MeshVertex {
    /// Local position.
    pub position: [f32; 3],
    /// Unit normal, transformed by the instance's normal basis.
    pub normal: [f32; 3],
    /// Material texture coordinate.
    pub uv: [f32; 2],
    /// Unit tangent and bitangent sign.
    pub tangent: [f32; 4],
}

impl MeshVertex {
    fn finite(&self) -> bool {
        self.position
            .iter()
            .chain(&self.normal)
            .chain(&self.uv)
            .chain(&self.tangent)
            .all(|value| value.is_finite())
    }

    pub(super) fn pack(&self, bytes: &mut Vec<u8>) {
        let record: crate::records::MeshVertex = bytemuck::cast(*self);
        bytes.extend_from_slice(bytemuck::bytes_of(&record));
    }
}

/// One indexed triangle list in its local space. Triangles wind
/// counter-clockwise seen from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntheticMesh {
    /// Vertices, at most the device's storage-binding limit over all meshes.
    pub vertices: Vec<MeshVertex>,
    /// Triangle-list indices into this mesh's own `vertices`.
    pub indices: Vec<u32>,
}

/// The largest admitted mesh coordinate magnitude. Upload admits transform
/// components up to 1e6, so a transformed bound (three basis products plus a
/// translation, then a unit light axis) stays below 1e37, inside `f32`'s
/// 3.4e38, through the Sun fit and containment.
const MESH_COORDINATE_LIMIT: f32 = 1e30;

pub(super) fn counts(vertices: &[MeshVertex], indices: &[u32]) -> Result<(u32, u32), ArenaError> {
    Ok((
        u32::try_from(vertices.len()).map_err(|_| ArenaError::Capacity)?,
        u32::try_from(indices.len()).map_err(|_| ArenaError::Capacity)?,
    ))
}

/// Check a mesh and return its local bounds.
pub(super) fn check(vertices: &[MeshVertex], indices: &[u32]) -> Result<[[f32; 3]; 2], ArenaError> {
    if indices.is_empty() || !indices.len().is_multiple_of(3) {
        return Err(ArenaError::NotTriangles);
    }
    let (vertex_count, _) = counts(vertices, indices)?;
    if let Some(&index) = indices.iter().find(|&&index| index >= vertex_count) {
        return Err(ArenaError::IndexOutOfRange {
            index,
            vertex_count,
        });
    }
    if !vertices.iter().all(MeshVertex::finite) {
        return Err(ArenaError::NonFinite);
    }
    let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
    // Only referenced vertices bound the mesh.
    for &index in indices {
        let position = vertices[index as usize].position;
        if position
            .iter()
            .any(|value| value.abs() > MESH_COORDINATE_LIMIT)
        {
            return Err(ArenaError::CoordinateLimit);
        }
        for axis in 0..3 {
            bounds[0][axis] = bounds[0][axis].min(position[axis]);
            bounds[1][axis] = bounds[1][axis].max(position[axis]);
        }
    }
    Ok(bounds)
}
