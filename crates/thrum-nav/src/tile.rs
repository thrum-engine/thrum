//! The grid square, its convex polygons and the version that identifies the builder and bytes.

pub(crate) mod builder;
mod bytes;

use thrum_core::profile::Number;

use crate::{TILE_CELLS, geometry::n};

/// Most corners of one polygon.
pub const MAX_VERTS: usize = 6;
/// A polygon edge with nothing beyond it.
pub(crate) const NO_NEIGHBOR: u16 = u16::MAX;
/// Marks an edge on a side of the tile's square, with the side in the low bits.
pub(crate) const PORTAL: u16 = 0x8000;

/// Version of the builder and the byte form.
pub const BUILDER_VERSION: u32 = 2;

/// One convex polygon of a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Polygon {
    /// Indices into the tile's vertices, in order round the polygon.
    pub vertices: [u16; MAX_VERTS],
    /// For each edge: a polygon of this tile, a portal to a side, or nothing.
    pub neighbors: [u16; MAX_VERTS],
    /// Number of corners, from three through six.
    pub count: u8,
    /// Nav area, zero for plain ground.
    pub area: u8,
    /// Nav gate whose ground this is, if any.
    pub gate: Option<u16>,
}

impl Polygon {
    /// The edge's neighbour in this tile, if it has one.
    pub fn inner_neighbor(&self, edge: usize) -> Option<u16> {
        let value = self.neighbors[edge];
        (value & PORTAL == 0).then_some(value)
    }

    /// The side of the tile the edge lies along, if it is a portal: 0 is -x,
    /// 1 is +z, 2 is +x and 3 is -z.
    pub fn portal_side(&self, edge: usize) -> Option<usize> {
        let value = self.neighbors[edge];
        (value != NO_NEIGHBOR && value & PORTAL != 0).then_some(usize::from(value & 3))
    }
}

/// Why tile bytes were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileError {
    /// The bytes end early or have bytes left over.
    Length,
    /// Another byte form or builder version.
    Version,
    /// The bytes are another tile's.
    Identity,
    /// A polygon names a vertex or neighbour outside the tile, or has a bad count.
    Index,
    /// A corner lies outside the tile's square or its height outside the
    /// padded bounds' vertical extent.
    Corner,
}

/// The mesh of one square of the tile grid. Vertices are x and z in cells
/// from the tile's corner and y in vertical cells from the world origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavTile {
    /// Place on the tile grid.
    pub coord: [i32; 2],
    /// Corners.
    pub vertices: Vec<[i32; 3]>,
    /// Convex polygons.
    pub polygons: Vec<Polygon>,
}

/// World position of a tile vertex.
pub(crate) fn world(agent_grid: (Number, Number), coord: [i32; 2], v: [i32; 3]) -> [Number; 3] {
    let (cs, ch) = agent_grid;
    [
        n(coord[0] * TILE_CELLS + v[0]) * cs,
        n(v[1]) * ch,
        n(coord[1] * TILE_CELLS + v[2]) * cs,
    ]
}
