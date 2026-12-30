//! Device resources shared by preparation, pass declarations and submitted observations.
use crate::{SunPath, WeatherMap, ground::products::GroundGpu, shapes::Shapes};
use std::sync::Arc;
use thrum_cloud_model::State;

pub(super) struct Prepared {
    pub(super) gap: u64,
    pub(super) placed_map: Option<crate::shapes::map::ShapeMap>,
    pub(super) recorded_placed_state: Option<Arc<State>>,
    pub(super) shapes: Option<Box<Shapes>>,
    pub(super) sky: Option<crate::layer::Layer>,
    pub(super) weather: WeatherMap,
    pub(super) sun: SunPath,
    pub(super) ground: Option<GroundGpu>,
    pub(super) queue: wgpu::Queue,
    pub(super) device_key: thrum_render::device::DeviceGeneration,
    pub(super) device: wgpu::Device,
    #[cfg(target_arch = "wasm32")]
    pub(super) ground_reference: Option<crate::sun_path::ground_reference::GroundReference>,
}
