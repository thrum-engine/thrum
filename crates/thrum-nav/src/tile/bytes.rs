//! Raw tiles and stored tiles carrying an input identity share one body.

use thrum_core::profile::Digest;

use super::{BUILDER_VERSION, MAX_VERTS, NO_NEIGHBOR, NavTile, PORTAL, Polygon, TileError};
use crate::{NavAgent, TILE_CELLS, TileId, agent::Grid, geometry::n};

const MAGIC: u32 = u32::from_le_bytes(*b"NAVT");
/// Opens a tile's stored form, which carries its identity.
const STORED_MAGIC: u32 = u32::from_le_bytes(*b"NAVS");

impl NavTile {
    /// Encode as little-endian words: magic, version, x and z, vertex and
    /// polygon counts, each vertex's x, y and z, and each polygon's count,
    /// area and gate (0xffff for none), corners and neighbours.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes =
            Vec::with_capacity(24 + self.vertices.len() * 12 + self.polygons.len() * 28);
        for word in [MAGIC, BUILDER_VERSION] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for word in self.coord {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for count in [self.vertices.len(), self.polygons.len()] {
            bytes.extend_from_slice(&u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
        }
        for vertex in &self.vertices {
            for word in vertex {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        for polygon in &self.polygons {
            bytes.push(polygon.count);
            bytes.push(polygon.area);
            bytes.extend_from_slice(&polygon.gate.unwrap_or(u16::MAX).to_le_bytes());
            for word in polygon.vertices.iter().chain(&polygon.neighbors) {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        bytes
    }

    /// Decode bytes for the tile at `coord`, checking every length and index.
    ///
    /// # Errors
    /// Refuses bytes that are cut short or too long, of another version, of
    /// another tile, or whose polygons point outside the tile.
    pub fn from_bytes(coord: [i32; 2], bytes: &[u8]) -> Result<Self, TileError> {
        let mut reader = Reader { bytes, at: 0 };
        if reader.u32()? != MAGIC || reader.u32()? != BUILDER_VERSION {
            return Err(TileError::Version);
        }
        reader.body(coord, i32::MIN..=i32::MAX)
    }

    /// The stored form, as a tile store holds it: magic, version and the
    /// tile's identity, then the byte form after its own magic and version.
    pub fn to_stored(&self, identity: TileId) -> Vec<u8> {
        let body = self.to_bytes();
        let mut bytes = Vec::with_capacity(body.len() + 16);
        for word in [STORED_MAGIC, BUILDER_VERSION] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for word in identity.0 {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&body[8..]);
        bytes
    }

    /// Decode a store's bytes for the tile of `agent` at `coord` with
    /// `identity`. Bytes from a store are input from outside: every length,
    /// index and corner is checked before use, and every allocation is
    /// bounded by the length of `bytes`.
    ///
    /// # Errors
    /// Refuses bytes that are cut short or too long, of another form or
    /// builder version, that carry another tile's identity or place, whose
    /// polygons or portals point outside the tile, or with a corner outside
    /// the tile's square or the vertical extent of its padded bounds.
    pub fn from_stored(
        agent: &NavAgent,
        coord: [i32; 2],
        identity: TileId,
        bytes: &[u8],
    ) -> Result<Self, TileError> {
        let mut reader = Reader { bytes, at: 0 };
        if reader.u32()? != STORED_MAGIC || reader.u32()? != BUILDER_VERSION {
            return Err(TileError::Version);
        }
        if [reader.u64()?, reader.u64()?] != identity.0 {
            return Err(TileError::Identity);
        }
        reader.body(coord, stored_heights(agent))
    }

    /// Digest of the byte form.
    pub fn digest(&self) -> u64 {
        let mut digest = Digest::default();
        digest.bytes(&self.to_bytes());
        digest.finish()
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

/// Vertical cells a corner may lie at: the padded bounds' vertical extent,
/// SIM-3D's domain, in the nav agent's cell height.
fn stored_heights(agent: &NavAgent) -> std::ops::RangeInclusive<i32> {
    let limit = (n(thrum_sim3d::DOMAIN_BOUND) / Grid::new(agent).ch)
        .ceil()
        .to_i32();
    -limit..=limit
}

impl Reader<'_> {
    /// Everything after the magic and version: place, counts, corners and polygons.
    fn body(
        &mut self,
        coord: [i32; 2],
        heights: std::ops::RangeInclusive<i32>,
    ) -> Result<NavTile, TileError> {
        if [self.i32()?, self.i32()?] != coord {
            return Err(TileError::Identity);
        }
        let vertex_count = self.u32()? as usize;
        let polygon_count = self.u32()? as usize;
        let expected = vertex_count
            .checked_mul(12)
            .and_then(|v| polygon_count.checked_mul(28).and_then(|p| v.checked_add(p)))
            .ok_or(TileError::Length)?;
        if self.bytes.len() - self.at != expected {
            return Err(TileError::Length);
        }
        let mut vertices = Vec::with_capacity(vertex_count);
        for _ in 0..vertex_count {
            let vertex = [self.i32()?, self.i32()?, self.i32()?];
            if !(0..=TILE_CELLS).contains(&vertex[0])
                || !(0..=TILE_CELLS).contains(&vertex[2])
                || !heights.contains(&vertex[1])
            {
                return Err(TileError::Corner);
            }
            vertices.push(vertex);
        }
        let mut polygons = Vec::with_capacity(polygon_count);
        for _ in 0..polygon_count {
            let count = self.u8()?;
            let area = self.u8()?;
            let gate = self.u16()?;
            let mut polygon = Polygon {
                vertices: [0; MAX_VERTS],
                neighbors: [NO_NEIGHBOR; MAX_VERTS],
                count,
                area,
                gate: (gate != u16::MAX).then_some(gate),
            };
            for slot in polygon.vertices.iter_mut().chain(&mut polygon.neighbors) {
                *slot = self.u16()?;
            }
            let used = usize::from(count);
            if !(3..=MAX_VERTS).contains(&used)
                || polygon.vertices[..used]
                    .iter()
                    .any(|&v| usize::from(v) >= vertex_count)
                || polygon.neighbors[..used].iter().any(|&nb| {
                    nb != NO_NEIGHBOR
                        && if nb & PORTAL == 0 {
                            usize::from(nb) >= polygon_count
                        } else {
                            nb & !PORTAL > 3
                        }
                })
            {
                return Err(TileError::Index);
            }
            polygons.push(polygon);
        }
        Ok(NavTile {
            coord,
            vertices,
            polygons,
        })
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], TileError> {
        let end = self.at.checked_add(N).ok_or(TileError::Length)?;
        let slice = self.bytes.get(self.at..end).ok_or(TileError::Length)?;
        self.at = end;
        slice.try_into().map_err(|_| TileError::Length)
    }
    fn u8(&mut self) -> Result<u8, TileError> {
        Ok(self.take::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, TileError> {
        Ok(u16::from_le_bytes(self.take()?))
    }
    fn u32(&mut self) -> Result<u32, TileError> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn i32(&mut self) -> Result<i32, TileError> {
        Ok(i32::from_le_bytes(self.take()?))
    }
    fn u64(&mut self) -> Result<u64, TileError> {
        Ok(u64::from_le_bytes(self.take()?))
    }
}
