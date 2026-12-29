//! Compare the complete host layout catalogue with the programs that consume it.

use crate::records::{
    RecordField, RecordLayout, RecordScalar, internal_layouts, layout, member, pod_layout,
};

impl RecordField for crate::synthetic::probe_volume::math::CascadeGpu {
    const KIND: Option<RecordScalar> = None;
}
impl RecordField for crate::synthetic::probe_volume::math::ProbeState {
    const KIND: Option<RecordScalar> = None;
}

/// Host layouts for shader reflection tooling.
pub fn layouts() -> Vec<RecordLayout> {
    let mut layouts = internal_layouts();
    layouts.extend([
        layout!(crate::abi::MaterialRecord, "MaterialRecord", base_rgba as "base", emissive_cutoff, surface, flags, texture_layers, transmission),
        layout!(crate::abi::InstanceRecord, "InstanceRecord", current, previous, normal, ids),
        layout!(crate::abi::light::DirectionalLight, "DirectionalLight", direction_to_light, irradiance, half_vector_fresnel, ambient_irradiance),
        layout!(crate::abi::light::EnvironmentLight, "EnvironmentLight", horizontal_irradiance, sky_diffuse, weather),
        layout!(crate::abi::light::WeatherFrame, "WeatherFrame", rain_view_proj, rain_metrics, rain_from, rain_state, weather_surface, weather_wind, weather_flash),
        layout!(crate::contribution::SecondaryViewRecord, "SecondaryViewRecord", view_proj, inverse_view_proj, unjittered_view_proj, inverse_unjittered_view_proj, camera, extent, clip_plane, options),
        layout!(crate::atmosphere::GpuSunMapping, "GpuSunMapping", region, plane_drift, path_border, far, near, middle),
        layout!(crate::atmosphere::GroundBandMapping, "GroundBandMapping", region, top_m, border_m, padding),
        layout!(crate::atmosphere::overlay::ChartLighting, "ChartLighting", mode, cloudy, haze, classifications),
        layout!(crate::atmosphere::overlay::ReflectionTags, "ReflectionTags", tags),
        layout!(crate::synthetic::probe_volume::math::CascadeGpu, "ProbeCascade", origin_cell, spacing, prev_origin_cell, reset),
        layout!(crate::synthetic::probe_volume::math::ProbeVolumeConfig, "ProbeVolumeConfig", cascades, schedule, filling, anew_from, rays, hysteresis, ray_rot_x, ray_rot_y, ray_rot_z, hurried_turn),
        layout!(crate::synthetic::probe_volume::math::ProbeVolumeRecord, "ProbeVolume", cascades, eye, padding, places),
        layout!(crate::synthetic::probe_volume::math::ProbeState, "ProbeState", offset, state, seen, sky, lamplit, last, hurry, bright),
        layout!(crate::synthetic::raytrace::batch::RayBatchConfig, "RayBatchConfig", ray_count, padding0 as "_pad0", padding1 as "_pad1", padding2 as "_pad2"),
        layout!(crate::synthetic::raytrace::batch::RayBatchRequest, "RayBatchRequest", origin, reach, direction, flags),
        layout!(crate::synthetic::raytrace::batch::RayBatchResult, "RayBatchResult", radiance, distance, hit_kind, lamps, bounced, sky),
        layout!(crate::synthetic::screen_reflection::ScreenReflectionFrame, "ScreenReflectionFrame", kept_view_proj, kept_inv_view_proj, current_to_previous, extent_phase_valid, drawn_tile_row, params, pixel),
        layout!(crate::synthetic::camera_bloom::GlowParams, "GlowParams", intensity, inv_weight, padding0, padding1),
    ]);
    layouts
}
