//! Collision pair tests, collider queries and fixed collision in the portable rules profile.

mod apart;
mod compound;
mod convex;
mod domain;
mod fixed;
mod hull;
mod index;
mod manifold;
mod movement;
mod pair;
mod predicates;
mod query;
mod ray;
mod shape;
mod sweep;
mod tree;
mod vector;

pub use compound::{
    CompoundBuildError, CompoundError, CompoundIndex, CompoundPlacement, CompoundShape, PartShape,
    PartSlot, PlacedPart, ShapePart, UnitTurn,
};
pub use convex::{ConvexHull, HullError, Hulls, MAX_HULL_CORNERS};
pub use domain::{
    CONTACT_TOLERANCE_DENOMINATOR, DOMAIN_BOUND, MAX_HALF_GAP_MOTION, QueryError, SweepGap,
};
pub use fixed::{
    FixedHit, FixedLevel, FixedNeighbor, FixedPrimitive, HeightTiles, Heightfield, MeshPlacement,
    MeshShape, MeshSource, Piece, PieceBuilder, PrimitiveId, SourceError, TILE_CELLS,
};
pub use index::{
    BoundsIndex, BuildError, Collider, ColliderIndex, IndexedHit, Neighbor, QueryCounts,
};
pub use manifold::{ContactManifold, ManifoldPoint, contact_manifold, face_contact_manifold};
pub use movement::{
    MAX_MOVE_CONTACTS, MAX_MOVE_LEGS, MAX_MOVE_MOTION, MOVE_SKIN_DENOMINATOR, MoveContact,
    MoveIndex, MoveLeg, MoveResting, MoveResult, MoveScene, MoveSettings, MoveSurface, MoveTarget,
    Surface, move_shape,
};
pub use pair::{Penetration, depth, distance, overlap};
pub use query::{RayMode, SweepMode};
pub use ray::{hit::RayHit, ray};
pub use shape::Shape;
pub use sweep::{SweepHit, sweep, sweep_two};
pub use vector::Vector3;

#[doc(hidden)]
pub const SIMULATION_BUILD: &str = env!("THRUM_SIMULATION_BUILD");
