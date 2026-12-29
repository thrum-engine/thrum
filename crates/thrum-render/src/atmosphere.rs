//! Earth atmosphere presentation on the renderer's existing device and graph.
//! The game supplies the sole Sun/time sample; no visual clock lives here.

mod aerosol;
mod frame;
pub use crate::memory::ViewVolumeStorage;
pub use aerosol::Aerosol;
pub use frame::{AtmosphereFrame, PLANET_GROUND, PLANET_RADIUS_METRES, VIEW_VOLUME_SETTLE_FRAMES};

pub(crate) mod camera;
pub(crate) mod charts;
pub(crate) mod transport;
pub(crate) mod volume;
pub use crate::lighting::cloud::{
    CLOUD_SHADER_SOURCE, GPU_CLOUD_PLANE_SHADER_SOURCE, GPU_CLOUD_SECTION_SHADER_SOURCE,
};
mod catalogue;
mod cloud;
mod environment;
pub(crate) mod gpu;
pub(crate) mod graph;
pub(crate) mod ground_band;
mod model;
mod night;
pub(crate) mod overlay;
pub(crate) mod products;
pub(crate) mod reflection;
pub(crate) mod spectrum;
pub(crate) mod stage;

pub use catalogue::HARVARD_1908;
pub(crate) use cloud::CloudPrepared;
pub use cloud::{GpuSunMapping, SunOpticalDepth};
pub use environment::{EnvironmentEpoch, EnvironmentFrame, SurfaceSun, TrueSun};
pub use gpu::medium::ViewVolumeMediumTarget;
pub(crate) use gpu::{AtmospherePrepared, aerial_view::SecondaryAerial};
pub(crate) use graph::overlay_reads;
pub use ground_band::{GroundBand, GroundBandMapping};
pub use products::{DirectSun, EnvironmentProducts};

#[cfg(test)]
mod tests;
