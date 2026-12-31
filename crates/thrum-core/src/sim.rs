//! Registered game simulation: checked identity, schedule access, one committed
//! tick and immutable endpoint leases. Concrete fields and rules belong to games.

#![cfg_attr(not(test), forbid(clippy::float_arithmetic))]

mod access;
mod clocked_world;
mod column_store;
mod column_world;
mod component;
mod crew;
mod dense_directory;
mod dispatch;
mod driven_world;
mod executor;
mod frame_threads;
mod history;
mod image;
mod input;
mod live_words;
mod permit;
mod publication;
mod rule_storage;
mod runtime;
mod schedule;
mod snapshot;
mod snapshot_ring;
#[cfg(test)]
mod tests;
mod transaction;
mod undo;
#[cfg(not(target_arch = "wasm32"))]
mod world_lane;
mod world_lifecycle;
mod world_task;

pub use clocked_world::{ClockedWorld, ClockedWorldError, WorldGame, WorldStep};
pub use column_world::image::ImageDirectory;
pub use column_world::{ChunkedVisit, EntityWriter, RegisteredWorldError};
pub use component::{ComponentKey, ComponentSchemaId};
pub use driven_world::{DrivenAdvance, DrivenWorld, DrivenWorldError, WorldDriver};
pub use frame_threads::{FrameThread, before_frame_work};
pub use history::{HistoryError, HistoryGame, RuntimeHistory};
pub use image::{RuleSetIdentity, WorldImageError};
pub use input::{ControlBinding, InputFrame, InputFrameError};
pub use publication::{
    PublicationChanges, PublicationPage, PublicationStamp, PublishedColumn, index::PublicationIndex,
};
pub use runtime::{
    ColumnRead, GameRuntime, LiveSlot, PublicationMode, Read2, ReadPermit, RegisteredSystem,
    RuleBarrier, RuntimeBlueprint, RuntimeCapture, RuntimeEndpoint, RuntimeError, RuntimeUndo,
    SystemPermits, TickError, TickGame, WorldRead, WorldTxn, WriteRead2,
    changes::{ChangePoint, ChangedSlots},
};
pub use access::{RuleColumn, RuleRows, RuleStorage, StructuralPermit, WritePermit};
pub use dispatch::{Crew, CrewPolicy, CrewSide, ExecutionMode, Executor};
pub use schedule::{
    Access, AccessKey, AccessMode, ComponentRegistry, RegistrationError, Schedule, ScheduleError,
    Stage, SystemId, SystemSpec,
};
pub use snapshot::{SnapshotId, StructuralChange};
pub use snapshot_ring::{DirtyPage, PublicationBusy, PublicationLane, SnapshotRing};
pub use transaction::{ComponentWrite, Edit, EditError, EditWriter};
#[cfg(not(target_arch = "wasm32"))]
pub use world_lane::{WorldLane, WorldLaneControls, WorldLaneFault, WorldLifecycleReply};
pub use world_lifecycle::{
    UnexpectedLifecycleReply, WorldLifecycle, WorldLifecyclePolicy, WorldLifecycleStatus,
};
#[cfg(not(target_arch = "wasm32"))]
pub use world_task::WorldTask;
pub use world_task::{WorldAdvance, WorldPublication, WorldUpdate};
