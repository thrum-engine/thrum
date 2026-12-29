//! Logical slots select from the authored mesh collection and its reserved live rows.

use super::{mesh::SyntheticMesh, mesh_rows};

/// One logical slot's mesh.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyntheticMeshChoice {
    /// The unit cube every scene without a selection draws.
    Cube,
    /// An index into [`SyntheticMeshes::meshes`].
    Mesh(u32),
}

/// Authored meshes and each logical instance slot's choice among them.
///
/// The choice belongs to the slot, not to an entity: it survives short
/// uploads, inactive slots, physical compaction and class changes, and an
/// entity that reuses a slot draws that slot's mesh. A row overrules it by
/// naming a mesh of its own ([`crate::abi::InstanceRecord::set_mesh`] and
/// [`crate::extract::RenderRow::with_mesh`]), on any tick.
///
/// Preparation checks the whole selection before any GPU work and refuses it
/// when:
/// - `slots` does not hold exactly one choice per scene instance;
/// - a choice names an index outside `meshes`;
/// - a mesh has no triangles, an index count that is not a multiple of
///   three, an index at or past its vertex count, or a non-finite value;
/// - a mesh has a referenced coordinate beyond ±1e30 m, so its transformed
///   bounds could not be represented;
/// - the meshes exceed the device's vertex or index storage limits.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntheticMeshes {
    /// Authored meshes, in addition to the cube.
    pub meshes: Vec<SyntheticMesh>,
    /// One choice per scene instance, in logical-slot order.
    pub slots: Vec<SyntheticMeshChoice>,
    /// Optional publication handshake for bounded live replacement of these rows.
    pub updates: Option<mesh_rows::MeshRows>,
}

impl SyntheticMeshes {
    /// How many meshes a row can choose among: the authored ones, and any
    /// spare places [`mesh_rows::MeshRows::with_spare_meshes`] reserved.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.updates
            .as_ref()
            .map_or(self.meshes.len(), mesh_rows::MeshRows::capacity)
    }
}
