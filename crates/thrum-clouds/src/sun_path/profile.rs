//! Sun-ray windows and their device limits, checked before allocating any targets.
use crate::{Error, WeatherMap};
use thrum_render::runtime::PipelineDevice;

/// One camera-following window of Sun-ray columns.
#[derive(Clone, Copy, Debug)]
pub struct SunLevel {
    /// Width of a column at the layer's base, in metres.
    pub texel: f64,
    /// Height samples, including the top and bottom, a multiple of four.
    pub slices: u32,
    /// Maximum age of this level's rows, in weather seconds.
    pub maximum_age: f64,
}

/// Resolution, reach and age bounds of the optical-depth product.
#[derive(Clone, Debug)]
pub struct SunProfile {
    /// Square extent of each Sun-ray window.
    pub size: u32,
    /// Fine, middle and horizon windows.
    pub levels: [SunLevel; 3],
    /// Composed ground-field extent.
    pub ground_size: u32,
    /// Floor of the path direction's elevation in radians.
    pub lowest_elevation: f64,
    /// Ground-field border width as a fraction of the field's width.
    pub border_fraction: f64,
}

pub(super) fn validate_profile(
    device: &PipelineDevice,
    weather: &WeatherMap,
    profile: &SunProfile,
) -> Result<(), Error> {
    if profile.size == 0
        || profile.ground_size < 4
        || !profile.ground_size.is_multiple_of(2)
        || profile.levels.iter().any(|l| {
            !l.texel.is_finite()
                || l.texel <= 0.0
                || l.slices < 8
                || l.slices % 4 != 0
                || !l.maximum_age.is_finite()
                || l.maximum_age <= 0.0
        })
        || profile.levels.windows(2).any(|x| x[0].texel >= x[1].texel)
        || !profile.lowest_elevation.is_finite()
        || !(0.0..std::f64::consts::FRAC_PI_2).contains(&profile.lowest_elevation)
        || profile.lowest_elevation == 0.0
        || !profile.border_fraction.is_finite()
        || !(0.0..0.5).contains(&profile.border_fraction)
        || profile.border_fraction == 0.0
        || weather.profile().texels.len() != 4
    {
        return Err(Error::Unsupported(
            "Sun path dimensions, cadence, border or weather levels",
        ));
    }
    let limits = device.limits();
    if profile.size.max(profile.ground_size) > limits.max_texture_dimension_2d
        || profile
            .levels
            .iter()
            .any(|level| level.slices / 4 > limits.max_texture_array_layers)
    {
        return Err(Error::DeviceLimit("Sun path texture limits"));
    }
    let cache_bytes = u64::from(profile.size).pow(2) * size_of::<u32>() as u64;
    let cache_bytes =
        cache_bytes.max(u64::from(profile.ground_size).pow(2) * size_of::<f32>() as u64);
    if cache_bytes > limits.max_storage_buffer_binding_size || cache_bytes > limits.max_buffer_size
    {
        return Err(Error::DeviceLimit("Sun path column and ground buffers"));
    }
    Ok(())
}
