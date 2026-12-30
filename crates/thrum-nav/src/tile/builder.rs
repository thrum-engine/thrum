//! Build tiles from the fixed level, keeping the working memory between builds.

use thrum_core::profile::Number;

use super::NavTile;
use crate::{
    NavAgent, NavLevel, TILE_CELLS,
    agent::Grid,
    contour::Contours,
    field::Field,
    input::{Primitive, tile_input},
    poly::{PolyBuilder, PolyMesh},
    raster::{Frame, Mark, Raster, RawSpan, Removal},
    region::Regions,
};

/// What one tile build did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuildCounts {
    /// Primitives in the tile input.
    pub primitives: usize,
    /// Solid spans rasterised.
    pub cells: usize,
    /// Walkable open spans.
    pub open_spans: usize,
}

/// One of the five steps of a tile build, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildStep {
    /// Rasterise the tile input into solid spans.
    Rasterise,
    /// Mark walkable tops and join neighbours.
    Walkable,
    /// Pull the walkable area back by the body's radius.
    Erode,
    /// Partition into regions and trace their outlines.
    Outline,
    /// Turn the outlines into convex polygons.
    Polygons,
}

impl BuildStep {
    /// The five steps in build order.
    pub const ALL: [Self; 5] = [
        Self::Rasterise,
        Self::Walkable,
        Self::Erode,
        Self::Outline,
        Self::Polygons,
    ];
}

/// Builds tiles, keeping its working memory between builds. One builder per worker.
#[derive(Default)]
pub struct TileBuilder {
    input: Vec<Primitive>,
    raster: Raster,
    raw: Vec<RawSpan>,
    removals: Vec<Removal>,
    marks: Vec<Mark>,
    field: Field,
    regions: Regions,
    contours: Contours,
    polys: PolyBuilder,
}

impl TileBuilder {
    /// Build the tile at `coord` from the level, reading nothing else.
    pub fn build(&mut self, level: NavLevel<'_>, agent: &NavAgent, coord: [i32; 2]) -> NavTile {
        self.build_counted(level, agent, coord).0
    }

    /// Build a tile and count its work.
    pub fn build_counted(
        &mut self,
        level: NavLevel<'_>,
        agent: &NavAgent,
        coord: [i32; 2],
    ) -> (NavTile, BuildCounts) {
        self.build_stepped(level, agent, coord, &mut |_| {})
    }

    /// Build a tile and count its work, telling `done` as each of the five
    /// steps ends, so a caller outside the rules can time them. Reading the
    /// tile input belongs to the first step.
    pub fn build_stepped(
        &mut self,
        level: NavLevel<'_>,
        agent: &NavAgent,
        coord: [i32; 2],
        done: &mut dyn FnMut(BuildStep),
    ) -> (NavTile, BuildCounts) {
        let grid = Grid::new(agent);
        tile_input(level, agent, coord, &mut self.input);
        let origin = coord.map(|t| t * TILE_CELLS - grid.border);
        let frame = Frame {
            origin,
            width: grid.width,
            grid,
        };
        self.raw.clear();
        self.removals.clear();
        self.marks.clear();
        for primitive in &self.input {
            self.raster.primitive(
                frame,
                primitive,
                &mut self.raw,
                &mut self.removals,
                &mut self.marks,
            );
        }
        let cells = self.raw.len();
        done(BuildStep::Rasterise);
        self.field.build(&grid, origin, &self.raw, &self.removals);
        let open_spans = self.field.spans.len();
        done(BuildStep::Walkable);
        self.field.erode(grid.radius);
        self.field.mark(origin, &self.marks);
        done(BuildStep::Erode);
        let min_area = usize::try_from(4 * grid.radius * grid.radius).unwrap_or(0);
        self.regions.build(&mut self.field, grid.border, min_area);
        self.contours.build(&self.field, grid.border, Number::ONE);
        done(BuildStep::Outline);
        let mut mesh = PolyMesh {
            vertices: Vec::new(),
            polygons: Vec::new(),
        };
        self.polys.build(&self.contours, grid.border, &mut mesh);
        done(BuildStep::Polygons);
        let tile = NavTile {
            coord,
            vertices: mesh.vertices,
            polygons: mesh.polygons,
        };
        let counts = BuildCounts {
            primitives: self.input.len(),
            cells,
            open_spans,
        };
        (tile, counts)
    }
}
