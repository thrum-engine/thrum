//! Stable row identities and the ranges that draws and ray builds address.

use crate::error::ArenaError;
use std::ops::Range;

/// Bytes per packed vertex in the storage buffer.
pub(in crate::synthetic) const VERTEX_BYTES: u64 = VERTEX_STRIDE as u64;
pub(super) const VERTEX_STRIDE: usize = size_of::<crate::records::MeshVertex>();
pub(super) const INDEX_BYTES: u64 = 4;

/// A stable mesh identity.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(in crate::synthetic) struct MeshId(pub(super) u32);

impl MeshId {
    /// The outward-wound cube, always row 0.
    pub(in crate::synthetic) const CUBE: Self = Self(0);
    /// The cube with each triangle's winding reversed, for the orthographic
    /// diagnostic. It shares the cube's vertices (base vertex 0), so a draw
    /// selects it by index-buffer offset alone, as the fixture always has.
    pub(in crate::synthetic) const CUBE_REVERSED: Self = Self(1);

    /// The orthographic diagnostic looks from -Z while retaining XY as clip XY.
    /// Both cube rows share vertices. Its opposite winding uses the second index range.
    pub(in crate::synthetic) fn cube_for(projection: crate::synthetic::view::Projection) -> Self {
        if matches!(
            projection,
            crate::synthetic::view::Projection::OrthographicFixture
        ) {
            Self::CUBE_REVERSED
        } else {
            Self::CUBE
        }
    }

    /// Rows before the scene's own meshes.
    pub(super) const BUILT_IN: usize = 2;

    pub(in crate::synthetic) fn row(self) -> u32 {
        self.0
    }

    /// The row at `index`, which the caller read from this arena.
    pub(in crate::synthetic) fn at(index: usize) -> Self {
        Self(u32::try_from(index).unwrap_or(u32::MAX))
    }

    pub(in crate::synthetic) fn selected(index: usize) -> Result<Self, ArenaError> {
        u32::try_from(index)
            .ok()
            .and_then(|v| v.checked_add(2))
            .map(Self)
            .ok_or(ArenaError::UnknownMesh)
    }
}

/// Where a mesh lives in the arena, in draw-argument terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::synthetic) struct MeshRow {
    pub(in crate::synthetic) first_index: u32,
    pub(in crate::synthetic) index_count: u32,
    pub(in crate::synthetic) base_vertex: u32,
    pub(in crate::synthetic) vertex_count: u32,
    /// Local-space minimum and maximum corners.
    pub(in crate::synthetic) bounds: [[f32; 3]; 2],
    pub(in crate::synthetic) cast_width: f32,
}

impl MeshRow {
    /// Index range and bounds shared by the camera and every caster list.
    pub(in crate::synthetic) fn visibility_record(
        &self,
    ) -> Result<crate::visibility::MeshRecord, ArenaError> {
        Ok(crate::visibility::MeshRecord {
            first_index: self.first_index,
            index_count: self.index_count,
            base_vertex: self.draw_base_vertex()?,
            bounds_min: self.bounds[0],
            bounds_max: self.bounds[1],
        })
    }

    pub(super) fn vertices(&self) -> Range<usize> {
        self.base_vertex as usize..(self.base_vertex + self.vertex_count) as usize
    }

    pub(super) fn indices(&self) -> Range<usize> {
        self.first_index as usize..(self.first_index + self.index_count) as usize
    }

    /// The draw's base vertex. Rows are admitted within `i32`, so this only
    /// fails on an arena built with limits past it.
    pub(in crate::synthetic) fn draw_base_vertex(&self) -> Result<i32, ArenaError> {
        i32::try_from(self.base_vertex).map_err(|_| ArenaError::Capacity)
    }

    /// This row's byte range in the index buffer.
    pub(in crate::synthetic) fn index_bytes(&self) -> Range<u64> {
        let range = self.indices();
        range.start as u64 * INDEX_BYTES..range.end as u64 * INDEX_BYTES
    }
}

/// GPU copies of the arena. Replaced whole when the arena outgrows them.
#[derive(Clone)]
pub(in crate::synthetic) struct ArenaBuffers {
    pub(in crate::synthetic) vertices: wgpu::Buffer,
    pub(in crate::synthetic) indices: wgpu::Buffer,
}
