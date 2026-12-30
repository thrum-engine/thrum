//! CPU water map and f64 surface oracle. Coordinates are metres in x/z order.
//! Preparation owns connectivity; queries share rows with the surface and conformance harness.
mod bed;
mod chop;
mod compartment;
mod conformance;
mod cut;
mod displacement;
mod error;
mod fall;
mod fall_bank;
mod flow;
mod hollows;
mod immersion;
mod map;
mod meter;
mod physics;
mod pyramid;
mod rain;
mod river;
mod routing;
mod samples;
mod section;
mod shore;
mod surf;
mod survey;
mod waves;
mod wind;

pub use bed::Bed;
pub use chop::Chop;
pub use compartment::jet::{JET_SIDES, JetInlet};
pub use compartment::slosh::{CylindricalSlosh, RectangularSlosh, SurfaceTransfer};
pub use compartment::{Compartment, Exchange, Opening};
pub use conformance::{Conformance, Provider, compare};
pub use cut::{Column, CutConfig, Sheet, SheetPoint, WholeCut, cut, highest_triangle};
pub use displacement::{Displacement, DisplacementCurve};
pub use error::WaterError;
pub use fall::{
    Below, Births, Fall, FallSegment, Impulse, PathPoint, PatternLoop, Plunge, PlungeProfile,
    SheetPattern, SheetProfile, SheetSample, loop_ticks,
};
pub use flow::{FlowBands, FlowBandsProfile, flow_frequency};
pub use hollows::{HollowOptics, Hollows, HollowsProfile, NO_HOLLOW};
pub use immersion::entry::solid::TranslatingSolid;
pub use immersion::entry::{EntryEnd, EntryLoad, EntryPoint, WaterEntry, WaterHull};
pub use immersion::{BodyMotion, SweptVolume, WaterLoad};
pub use map::{
    BRINK, Body, BodyKind, Chart, End, LakeCut, Map, MapSample, Profile, Row, SpillPatch, Spillway,
    Stage,
};
pub use meter::meter_light_factor;
pub use physics::{CAPILLARY_COEFFICIENT, GRAVITY, WATER_DENSITY};
pub use pyramid::BedPyramid;
pub use rain::surface::Support;
pub use rain::{
    CanopyGrid, Drop, Exposure, OpenSky, RainBands, RainBandsProfile, RainQuery, RateHistory,
    RingClass, RingTable,
};
pub use river::{
    EndKind, FallSamples, RIVER_FORMAT, RIVER_MAGIC, ReachSample, RiverEnd, RiverFile, RiverReach,
    UpperSample,
};
pub use routing::{RiverRouting, RiverStep};
pub use samples::{ChartSamples, FlowSample, Gauge, River, mix_fall};
pub use section::plunge::runup::{RunupProfile, SettledBeach};
pub use section::plunge::{BreakerRun, Runup};
pub use section::{BreakerSection, SectionPoint};
pub use shore::{Lag, ShoreConfig, ShoreTransform, Source, dispersion, shoaling};
pub use surf::profile::SurfProfile;
pub use surf::{SurfSheet, ThrowReach, shore_sector};
pub use survey::survey_current;
pub use waves::{Field, Limited, ShelterEnergies, Surface, limit, shelter};
pub use wind::wind_chop;
