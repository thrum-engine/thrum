//! World-space geometry, connected components and the edges joining loaded tiles.

use thrum_core::profile::Number;
use thrum_sim3d::Vector3;

use crate::{NavTile, Polygon, TILE_CELLS, agent::Grid, geometry::n, tile::world};

/// A polygon edge on one side of a tile, along that side's axis in global cells.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SideEdge {
    pub(crate) poly: u16,
    pub(crate) edge: u8,
    /// Global cell coordinates along the side of the edge's start and end.
    pub(crate) along: [i32; 2],
    /// Vertical cells of the edge's start and end.
    pub(crate) height: [i32; 2],
}

pub(crate) struct Loaded {
    pub(crate) tile: NavTile,
    pub(crate) world: Vec<Vector3>,
    pub(crate) bounds: Vec<[Vector3; 2]>,
    /// Whether polygon corners run anticlockwise in (x, z).
    pub(crate) anticlockwise: Vec<bool>,
    pub(crate) sides: [Vec<SideEdge>; 4],
    /// Each polygon's component: polygons joined through inner edges share one.
    pub(crate) component: Vec<u16>,
}

impl Loaded {
    /// Work out once what the queries ask of a tile's polygons.
    pub(crate) fn new(tile: NavTile, grid: &Grid) -> Self {
        let scale = (grid.cs, grid.ch);
        let world: Vec<Vector3> = tile
            .vertices
            .iter()
            .map(|&v| {
                let [x, y, z] = world(scale, tile.coord, v);
                Vector3::new(x, y, z)
            })
            .collect();
        let mut bounds = Vec::with_capacity(tile.polygons.len());
        let mut anticlockwise = Vec::with_capacity(tile.polygons.len());
        let mut sides: [Vec<SideEdge>; 4] = Default::default();
        for (index, polygon) in tile.polygons.iter().enumerate() {
            let count = usize::from(polygon.count);
            let points: Vec<Vector3> = polygon.vertices[..count]
                .iter()
                .map(|&v| world[usize::from(v)])
                .collect();
            bounds.push(
                points
                    .iter()
                    .skip(1)
                    .fold([points[0], points[0]], |[lo, hi], p| {
                        [
                            Vector3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)),
                            Vector3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)),
                        ]
                    }),
            );
            let mut twice_area = 0i64;
            for e in 0..count {
                let a = tile.vertices[usize::from(polygon.vertices[e])];
                let b = tile.vertices[usize::from(polygon.vertices[(e + 1) % count])];
                twice_area += i64::from(a[0]) * i64::from(b[2]) - i64::from(b[0]) * i64::from(a[2]);
                if let Some(side) = polygon.portal_side(e) {
                    let axis = if side % 2 == 0 { 2 } else { 0 };
                    let base = tile.coord[axis / 2] * TILE_CELLS;
                    sides[side].push(SideEdge {
                        poly: u16::try_from(index).unwrap_or(u16::MAX),
                        edge: u8::try_from(e).unwrap_or(u8::MAX),
                        along: [base + a[axis], base + b[axis]],
                        height: [a[1], b[1]],
                    });
                }
            }
            anticlockwise.push(twice_area > 0);
        }
        let component = components(&tile);
        Self {
            tile,
            world,
            bounds,
            anticlockwise,
            sides,
            component,
        }
    }
}

/// Label polygons by the component their inner edges join them into.
fn components(tile: &NavTile) -> Vec<u16> {
    let mut label = vec![u16::MAX; tile.polygons.len()];
    let mut next = 0u16;
    for start in 0..tile.polygons.len() {
        if label[start] != u16::MAX {
            continue;
        }
        label[start] = next;
        let mut stack = vec![start];
        while let Some(index) = stack.pop() {
            let polygon = &tile.polygons[index];
            for edge in 0..usize::from(polygon.count) {
                if let Some(other) = polygon.inner_neighbor(edge) {
                    let other = usize::from(other);
                    if other < label.len() && label[other] == u16::MAX {
                        label[other] = next;
                        stack.push(other);
                    }
                }
            }
        }
        next = next.saturating_add(1);
    }
    label
}

/// Where two side edges overlap by a positive length with floors within a
/// step, as fractions along the first.
pub(crate) fn overlap(grid: &Grid, mine: SideEdge, theirs: SideEdge) -> Option<(Number, Number)> {
    let (a0, a1) = (mine.along[0], mine.along[1]);
    let (lo, hi) = (a0.min(a1), a0.max(a1));
    let (b_lo, b_hi) = (
        theirs.along[0].min(theirs.along[1]),
        theirs.along[0].max(theirs.along[1]),
    );
    let (start, end) = (lo.max(b_lo), hi.min(b_hi));
    if end <= start || a0 == a1 {
        return None;
    }
    let height = |edge: SideEdge, at: i32| {
        let [s, e] = edge.along;
        n(edge.height[0]) + n(edge.height[1] - edge.height[0]) * n(at - s) / n(e - s)
    };
    let climb = n(grid.climb);
    for at in [start, end] {
        if (height(mine, at) - height(theirs, at)).abs() > climb {
            return None;
        }
    }
    let fraction = |at: i32| n(at - a0) / n(a1 - a0);
    let (t0, t1) = (fraction(start), fraction(end));
    Some((t0.min(t1), t0.max(t1)))
}

pub(crate) fn corners<'a>(
    loaded: &'a Loaded,
    polygon: &'a Polygon,
) -> impl Iterator<Item = Vector3> + 'a {
    polygon.vertices[..usize::from(polygon.count)]
        .iter()
        .map(|&v| loaded.world[usize::from(v)])
}
