//! Stable polygon order and the path shared by searches and held routes.

use thrum_core::profile::Number;
use thrum_sim3d::Vector3;

use crate::NavFilter;

/// A polygon's identity: its tile, then its index there. Searches break ties
/// by this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PolyRef {
    /// Tile on the grid.
    pub tile: [i32; 2],
    /// Polygon in the tile.
    pub poly: u16,
}

/// A point on the mesh, with the ground it lies on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavPoint {
    /// The point.
    pub at: Vector3,
    /// The polygon it lies on.
    pub poly: PolyRef,
    /// That polygon's nav area.
    pub area: u8,
    /// That polygon's nav gate, if it is a gate's ground.
    pub gate: Option<u16>,
}

/// How a path search ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathOutcome {
    /// The path reaches the goal's nearest point.
    Complete,
    /// The search reached its work limit, or the goal is beyond the built
    /// tiles. The path is the best way towards the goal; walk it and ask again.
    Incomplete,
    /// A finished search found no way: the goal cannot be reached, or it has
    /// no nearest point and lies inside the built tiles, off the mesh. The
    /// path leads to the reachable point nearest the goal.
    NoWay,
}

/// A path: the polygons it crosses, the corners a walker turns at, and the
/// generation of every tile it crosses.
#[derive(Debug, Clone, PartialEq)]
pub struct NavPath {
    /// Polygons from start to end.
    pub corridor: Vec<PolyRef>,
    /// Points to walk to in turn, from the start point to the end point.
    pub corners: Vec<Vector3>,
    /// How the search ended.
    pub outcome: PathOutcome,
    /// Polygons the search took from its open list.
    pub visited: usize,
    /// Nodes of the coarse graph a long search settled first, zero for a path
    /// found without it.
    pub coarse: usize,
    /// Each tile crossed, with its generation when the path was found.
    pub generations: Vec<([i32; 2], u32)>,
    /// The search's cost to the end of the path: each stretch's length times
    /// its area's multiplier, plus each shut gate's added cost.
    pub cost: Number,
    /// Each nav gate the path enters, in path order.
    pub crossings: Vec<GateCrossing>,
    /// Each nav link the path crosses, in path order.
    pub links: Vec<LinkStep>,
    /// The filter the path was found under.
    pub filter: NavFilter,
}

/// A nav link a path crosses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkStep {
    /// The link's identity.
    pub link: u32,
    /// Its generation when the path was found.
    pub generation: u32,
    /// Its kind, the game's number.
    pub kind: u32,
    /// Near end, as attached on the mesh.
    pub near: Vector3,
    /// Far end, as attached on the mesh.
    pub far: Vector3,
    /// The link's cost in path length units.
    pub cost: Number,
    /// Index in the path's corners of the far end (`corner - 1` is the near end).
    pub corner: usize,
    /// Index in the corridor of the polygon at the far end.
    pub entry: usize,
}

/// A nav gate a path enters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateCrossing {
    /// The gate.
    pub gate: u16,
    /// Its generation when the path was found.
    pub generation: u32,
    /// The gate stop: where the path enters the gate's ground.
    pub stop: Vector3,
    /// Index in the path's corners of the first corner after the stop.
    /// While the gate was shut when the path was found, the stop is a corner
    /// itself, just before this one.
    pub corner: usize,
    /// Whether the stop is one of the path's corners, because the gate was
    /// shut when the path was found.
    pub in_corners: bool,
    /// Index in the corridor of the first polygon of the gate's ground.
    pub entry: usize,
}

impl NavPath {
    /// Whether the path reaches the goal.
    pub fn is_complete(&self) -> bool {
        self.outcome == PathOutcome::Complete
    }

    /// Sum of the walked legs' straight distances plus each nav link's cost.
    pub fn length(&self) -> Number {
        let mut sum = Number::ZERO;
        for (i, pair) in self.corners.windows(2).enumerate() {
            if let Some(step) = self.links.iter().find(|l| l.corner == i + 1) {
                sum = sum + step.cost;
            } else {
                sum = sum + (pair[1] - pair[0]).length();
            }
        }
        sum
    }
}

/// One generation key per distinct tile, in save order.
pub(crate) fn corridor_tiles(corridor: &[PolyRef]) -> Vec<[i32; 2]> {
    let mut tiles: Vec<_> = corridor.iter().map(|p| p.tile).collect();
    tiles.sort_unstable();
    tiles.dedup();
    tiles
}
