//! Navigation meshes built from fixed 3D collision, and the path queries over
//! them, in the portable rules profile.
//!
//! The method is Recast's (voxelise, filter, erode, partition, trace, polygonise)
//! and Detour's (polygon search and funnel), written again in Rust and altered. Their
//! notice is `RECAST-LICENSE` in this package.

mod agent;
mod coarse;
mod contour;
mod field;
mod filter;
mod geometry;
mod ground;
mod input;
mod mesh;
mod overlay;
mod path;
mod poly;
mod portal;
mod query;
mod raster;
mod region;
mod route;
mod state;
mod table;
mod tile;
mod tree;

pub use agent::{
    AgentError, BORDER_CELLS, CELL_DIVISIONS, HEIGHT_DIVISIONS, MAX_AREA, NavAgent, TILE_CELLS,
};
pub use filter::NavFilter;
pub use ground::{Around, Ground, Lead, MadeTile, Spot};
pub use input::{
    AreaBox, NavBox, NavGate, NavLevel, NavLink, NavSolid, TileId, TilePrice, tile_price,
    tile_price_for_version,
};
pub use mesh::{
    BuildJob, Demand, Interest, MemoryStore, NavMesh, NoStore, ReadyCounts, StepReport, TileStore,
    level_tiles, level_tiles_within,
};
pub use overlay::{
    LinkFault, OverlayGate, OverlayGeometry, OverlayLink, OverlayLinkState, OverlayPolygon,
    OverlayRoute, OverlayTile, OverlayTileState,
};
pub use path::{GateCrossing, LinkStep, NavPath, NavPoint, PathOutcome, PolyRef};
pub use portal::{NavPortalState, TravelState};
pub use query::{NearLink, NextCorner, Stale};
pub use route::{
    DEFAULT_ROUTE_ALLOWANCE, DEFAULT_SEARCH_LIMIT, Next, RoutePassReport, RouteRequest,
    RouteSearch, RouteView,
};
pub use state::{GateState, LinkState, NavState, Queued, TileSlot, TileStatus};
pub use tile::{
    BUILDER_VERSION, MAX_VERTS, NavTile, Polygon, TileError,
    builder::{BuildCounts, BuildStep, TileBuilder},
};
pub use tree::Tree;
