//! Deterministic, renderer-free cloud weather and optical references.
//!
//! Distances are metres, time is weather seconds, extinction is m⁻¹ and optical
//! depth is dimensionless. The game supplies all type and placement data.
mod error;
mod field;
mod forest;
mod front;
mod ground;
mod lattice;
mod library;
mod medium;
mod noise;
mod optics;
mod shape;
mod state;
mod visibility;

use lattice::{smooth, unit};

/// Production sources that define the heaped field, for renderer qualification.
pub fn heaped_form_sources() -> [&'static str; 9] {
    [
        concat!(
            include_str!("field.rs"),
            include_str!("field/cell.rs"),
            include_str!("field/query.rs"),
            include_str!("lattice.rs"),
        ),
        concat!(
            include_str!("field/puff.rs"),
            include_str!("field/puff/clusters.rs"),
            include_str!("field/puff/generation.rs"),
        ),
        include_str!("field/puff/shape.rs"),
        include_str!("field/plume.rs"),
        include_str!("field/billow.rs"),
        include_str!("field/tower.rs"),
        include_str!("field/puff/column.rs"),
        concat!(
            include_str!("noise.rs"),
            include_str!("noise/sample.rs"),
            include_str!("noise/texels.rs"),
        ),
        concat!(
            include_str!("state.rs"),
            include_str!("state/parameters.rs"),
        ),
    ]
}

pub use error::Error;
pub use field::billow::{
    PLUME_BASE, PLUME_BILLOWS, PLUME_CREASE, PLUME_EDGE, PLUME_FINE_STRETCH, PLUME_FOOT,
    PLUME_FRAY, PLUME_RISE, plume_edge_density,
};
pub use field::cell::{Cell, HeapedPlume};
pub use field::plume::{HEAPED_PLUME_PROFILES, HEAPED_PLUME_SIDE};
pub use field::puff::{
    HEAPED_FIRM_POWER, HeapedCell, HeapedPuff, HeapedShape, HeapedSphere, PUFF_FINE_STRETCH,
    ProceduralColumn,
};
pub use field::query::{Conformance, Sample};
pub use field::{
    Column, Density, Field, HEAPED_COARSE_SCALE, HEAPED_FINE_OFFSET, HeapedForm, Profile, Type,
};
pub use forest::{
    DayChange, DayEdit, DayPhase, DayRate, FOREST_DAY_SECONDS, ForestDay, WeatherSelection,
};
pub use front::precipitation::{Precipitation, PrecipitationSample};
pub use front::{
    Cirrus, ColdPool, Condensate, Deck, ElevatedLayer, Front, FrontFrame, IceFeed, IcePlume,
    IceSpread, Inversion, Marine, MixedLayer, Overrun, Parcel, Ridge, RidgeLayer, Sounding,
};
pub use ground::exchange::{GroundState, MistPatch, MistSample, MistSurface};
pub use ground::radiation::GroundRadiation;
pub use ground::{Affinity, Fog, Ground, GroundProfile, Surface, SurfacePoint};
pub use library::{HashedShapes, PlacedLibrary, PlacedSlab, ShapeSource};
pub use medium::{Coefficients, Handover, Light};
pub use noise::{BANK_NOISE_PERIOD, DETAIL_PERIOD, DETAIL_SIZE, SHAPE_PERIOD, SHAPE_SIZE};
pub use optics::{Phase, PhaseTable, Segment};
pub use shape::{Footprint, Shape};
pub use state::{AirMotion, AirWake, Directed, Parameters, State, TOWER_RADIUS, Tower, TowerShade};
pub use visibility::{Answer, Fidelity, SunPath, Weather, aerosol_extinction, visual_range};
