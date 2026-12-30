//! GPU weather products. The game supplies the field's type data and committed state.
mod attribution;
mod error;
mod field_overlay;
mod ground;
mod layer;
mod noise;
mod noise_product;
mod open_sky;
mod passes;
mod shade;
mod shapes;
mod sun_path;
mod weather;
mod weather_volume;

pub use error::Error;
pub use field_overlay::FieldOverlay;
pub use ground::{GroundConfig, GroundField, GroundProducts};
pub use layer::front::{FrontReport, front_extinction};
pub use layer::light_cache::{LightRecord, LocalLight, NoLightCache};
pub use layer::{SkyProducts, SkyProfile};
pub use open_sky::OpenSky;
#[cfg(target_arch = "wasm32")]
pub use shade::{CloudSubmission, HeapedRecord, VolumeSubmission};
pub use shade::{
    CloudView, Shade, ShadeConfig, WeatherInput, WeatherPublisher, WeatherVolumeReadback,
};
pub use shapes::{ShapesConfig, ShapesReport};
pub use sun_path::{SunLevel, SunPath, SunProfile};
pub use weather::rows::RowStamp;
pub use weather::{WeatherMap, WeatherProfile, far_form};
pub use weather_volume::{
    CoarseLevel, CoarseRecord, HeapedReader, WeatherVolume, WeatherVolumeKeys,
    WeatherVolumeProfile, WeatherVolumeVoxel,
};

/// Stable identity of the heaped form used by the weather map and volume.
pub fn form_digest() -> &'static str {
    use sha2::{Digest as _, Sha256};
    static DIGEST: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DIGEST.get_or_init(|| {
        let mut hash = Sha256::new();
        let renderer = [
            far_form(),
            concat!(include_str!("weather.rs"), include_str!("weather/rows.rs"),),
            include_str!("weather.wgsl"),
            include_str!("weather/plume_column.wgsl"),
            concat!(
                include_str!("weather_volume/geometry.rs"),
                include_str!("weather_volume/layout.rs"),
            ),
            include_str!("weather_volume/plume.wgsl"),
            include_str!("weather_volume/fill.wgsl"),
            weather_volume::READ_SHADER,
            include_str!("weather_volume/threshold.wgsl"),
            include_str!("weather_volume/material.wgsl"),
            include_str!("noise.rs"),
            include_str!("weather_volume/density.wgsl"),
            concat!(
                include_str!("weather_volume/far.rs"),
                include_str!("weather_volume/profiles.rs"),
            ),
            include_str!("layer/trace.wgsl"),
            include_str!("layer/trace_library.wgsl"),
            include_str!("layer/light_cache.wgsl"),
            include_str!("layer/source_light.wgsl"),
            include_str!("layer/sun.wgsl"),
            include_str!("layer/sun_windows.wgsl"),
            include_str!("layer/resolve.wgsl"),
            include_str!("layer/compose.wgsl"),
            include_str!("layer/stop_pixels.wgsl"),
            include_str!("layer/cube.wgsl"),
            include_str!("layer/overlay.wgsl"),
            include_str!("sun_path.wgsl"),
        ];
        for source in thrum_cloud_model::heaped_form_sources()
            .into_iter()
            .chain(renderer)
        {
            hash.update((source.len() as u64).to_le_bytes());
            hash.update(source);
        }
        hash.update(thrum_cloud_model::HEAPED_PLUME_PROFILES);
        format!("{:x}", hash.finalize())
    })
}

/// Identify the rendering form together with the scenario's form selectors.
pub fn form_digest_with_settings(settings: &[u64]) -> String {
    use sha2::{Digest as _, Sha256};
    let mut hash = Sha256::new();
    hash.update(form_digest());
    for setting in settings {
        hash.update(setting.to_le_bytes());
    }
    format!("{:x}", hash.finalize())
}
