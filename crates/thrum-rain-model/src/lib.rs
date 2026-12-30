//! Rain on the CPU, in f64, with no graphics device: the tree of hollows a bed is cut into,
//! the fill step that fills, spills, merges and parts puddles with its water account,
//! exposure under the shelters a game gives, the ground's stores and the wetness function,
//! the wet look's reference, and a raindrop's rings and the tables the rain bands read. Coordinates are metres, x/z on the ground and
//! y up; rain and drying are kilograms of water a square metre a second.
//!
//! The rain state is plain data a game keeps in its world and steps with the tick. The map
//! reads it through [`Tree::water_hollows`], a hollows body in `thrum-water-model`.
mod canopy;
mod error;
mod fill;
mod flight;
mod ground;
mod impact;
mod interval;
mod look;
mod moving;
mod profile;
mod rings;
mod schedule;
mod shelter_grid;
mod source;
mod spatial;
mod state;
mod tree;
mod weather;

pub use canopy::{Canopy, Shelter};
pub use error::RainError;
pub use fill::{Account, LeafGain, RainState, TickReport};
pub use flight::RainFlight;
pub use ground::{
    Flow, GroundClass, GroundStores, MAX_CLASSES, REACHES, Store, WetPoint, Wetness, band_fill,
    band_step, reach_weights, relief_share, shore_fill, sky_share, wetness, wetness_at,
};
pub use impact::{
    DropPhases, DropScratch, DropSurface, FallingDrop, Impact, Receiver, ScheduledImpact,
};
pub use interval::{ApplyOutcome, RainExchange, RainInterval, RainReceipt, StreamCursor};
pub use look::{FILM_REFLECTANCE, Material, porosity, wet_albedo, wet_look};
pub use moving::contacts::MovingContact;
pub use moving::{MovingPatch, MovingReceipt, MovingReceiver, ReceiverMotion};
pub use profile::Profile;
pub use rings::{Raindrop, Ring, RingProfile, Water, Wavenumbers, drops_over, marshall_palmer};
pub use schedule::{ImpactSchedule, RainImpacts, RainReceivers, RainWindow, ReceiverField};
pub use shelter_grid::{ShelterGrid, ShelterHit, ShelterSlice};
pub use source::{Rain, RainSource};
pub use spatial::{Drain, RainPatch, RainTerrain, RainTiles, SpatialReceipt};
pub use thrum_cloud_model::{Precipitation, PrecipitationSample};
pub use tree::{Ground, Node, SmallHollow, Tree};
pub use weather::{DropHistory, RainField, RainRegion};
