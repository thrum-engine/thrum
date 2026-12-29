//! The shared volume grid, resolve stages, and sampling functions.

use crate::{render_config::CloudVariant, shaders::wgsl};

pub(super) const INTERVALS: u32 = 80;
pub(crate) const NEAR_INTERVALS: u32 = 40;
pub(crate) const RESOLVE_INTERVALS: u32 = INTERVALS;
pub(crate) const RESOLVE_BANK_LAYERS: u32 = RESOLVE_INTERVALS + 1;
pub(super) const NEAR_DISTANCE: f32 = 500.0;
const HISTORY_GAIN: f32 = 262_144.0;
pub(super) const WIDTH: u32 = 160;
pub(super) const HEIGHT: u32 = 90;

pub(crate) fn base_layers(depth_factor: u8) -> u32 {
    INTERVALS * u32::from(depth_factor) + 2
}

pub(super) fn extent(depth_factor: u8) -> [u32; 3] {
    [
        WIDTH,
        HEIGHT,
        base_layers(depth_factor) + RESOLVE_BANK_LAYERS,
    ]
}

pub(crate) use crate::render_config::DepthGrid;

impl DepthGrid {
    pub(in crate::atmosphere) fn source(self, near: u32) -> String {
        let layers = near * 2;
        let logarithmic = matches!(self, Self::Logarithmic);
        format!(
            "const VOLUME_LOG_DEPTH = {logarithmic};\nconst VOLUME_INTERVALS = {layers}u;\nconst VOLUME_NEAR_LAYERS = {near}u;\n\
         const VOLUME_RESOLVE_INTERVALS = {RESOLVE_INTERVALS}u;\n\
         const VOLUME_RESOLVE_BANK_LAYERS = {RESOLVE_BANK_LAYERS}u;\n\
         const VOLUME_NEAR_DISTANCE = {NEAR_DISTANCE:?};\nconst VOLUME_HISTORY_GAIN = {HISTORY_GAIN:?};\n{}",
            wgsl!("atmosphere/volume_grid.wgsl")
        )
    }
}

pub(crate) fn aerial_source(grid: DepthGrid) -> String {
    format!(
        "{}{}",
        concat!(
            wgsl!("records/observer.wgsl"),
            wgsl!(@bytes "synthetic_aerial.wgsl"),
            wgsl!(@file "atmosphere/aerial_record.wgsl"),
            wgsl!(@file "synthetic/forward/aerial_uv.wgsl"),
            wgsl!(@bytes "atmosphere/volume_sample.wgsl"),
            wgsl!(@bytes "atmosphere/aerial_beyond.wgsl"),
            wgsl!(@bytes "atmosphere/volume_aerial_decode.wgsl")
        ),
        grid.source(NEAR_INTERVALS)
    )
}

pub(crate) fn forward_resolve_source(
    mapped_sun: crate::synthetic::scene_source::MappedSunFilter,
    sun: crate::capabilities::SunShadowMethod,
    cloud: CloudVariant,
) -> String {
    use crate::synthetic::scene_source::MappedSunFilter;
    let terrain = if sun == crate::capabilities::SunShadowMethod::Traced {
        "fn forward_air_terrain_visibility(point: vec3<f32>, depth: f32) -> f32 {
    let direction = light.direction_to_light.xyz;
    return select(1.0, 0.0, shadow_ray_blocked(point, direction, 1e30));
}\n"
    } else if matches!(
        mapped_sun,
        MappedSunFilter::LocalScalar | MappedSunFilter::WideScalar | MappedSunFilter::TerrainScalar
    ) {
        "fn forward_air_cascade(index: u32, point: vec3<f32>) -> f32 {
    let clip = shadows.light_view_proj[index] * vec4(point, 1.0);
    let p = clip.xyz / clip.w;
    let uv = p.xy * vec2(0.5, -0.5) + vec2(0.5);
    if any(uv < vec2(0.0)) || any(uv > vec2(1.0)) || p.z < 0.0 || p.z > 1.0 {
        return 1.0;
    }
    let compare_depth = p.z + shadows.cascade_metrics[index].w;
    let size = f32(textureDimensions(shadow_maps).x);
    let coord = uv * size - 0.5;
    let base = floor(coord);
    let frac = coord - base;
    let extent = vec2(size - 1.0);
    let c00 = vec2<i32>(clamp(base, vec2(0.0), extent));
    let c10 = vec2<i32>(clamp(base + vec2(1.0, 0.0), vec2(0.0), extent));
    let c01 = vec2<i32>(clamp(base + vec2(0.0, 1.0), vec2(0.0), extent));
    let c11 = vec2<i32>(clamp(base + vec2(1.0), vec2(0.0), extent));
    let depths = vec4(
        textureLoad(shadow_maps, c00, i32(index), 0),
        textureLoad(shadow_maps, c10, i32(index), 0),
        textureLoad(shadow_maps, c01, i32(index), 0),
        textureLoad(shadow_maps, c11, i32(index), 0));
    let lit = select(vec4(0.0), vec4(1.0), vec4(compare_depth) >= depths);
    return mix(mix(lit.x, lit.y, frac.x), mix(lit.z, lit.w, frac.x), frac.y);
}
fn forward_air_terrain_visibility(point: vec3<f32>, depth: f32) -> f32 {
    let choice = sun_cascade_choice(shadows.profile, shadows.cascade_metrics[0].x, depth);
    if choice.fade >= 1.0 { return 1.0; }
    var value = forward_air_cascade(choice.layer, point);
    if choice.blend > 0.0 {
        value = mix(value, forward_air_cascade(choice.layer + 1u, point), choice.blend);
    }
    return mix(value, 1.0, choice.fade);
}\n"
    } else {
        "fn forward_air_cascade(index: u32, point: vec3<f32>) -> f32 {
    let clip = shadows.light_view_proj[index] * vec4(point, 1.0);
    let p = clip.xyz / clip.w;
    let uv = p.xy * vec2(0.5, -0.5) + vec2(0.5);
    if any(uv < vec2(0.0)) || any(uv > vec2(1.0)) || p.z < 0.0 || p.z > 1.0 {
        return 1.0;
    }
    let compare_depth = p.z + shadows.cascade_metrics[index].w;
    let size = f32(textureDimensions(shadow_maps).x);
    let coord = uv * size - 0.5;
    let base = floor(coord);
    let frac = coord - base;
    let extent = vec2(size - 1.0);
    var depths: vec4<f32>;
    if all(base >= vec2(0.0)) && all(base + vec2(1.0) <= extent) {
        depths = textureGather(shadow_maps, shadow_filter_sampler, (base + 1.0) / size, i32(index)).wzxy;
    } else {
        let c00 = vec2<i32>(clamp(base, vec2(0.0), extent));
        let c10 = vec2<i32>(clamp(base + vec2(1.0, 0.0), vec2(0.0), extent));
        let c01 = vec2<i32>(clamp(base + vec2(0.0, 1.0), vec2(0.0), extent));
        let c11 = vec2<i32>(clamp(base + vec2(1.0), vec2(0.0), extent));
        depths = vec4(
            textureLoad(shadow_maps, c00, i32(index), 0),
            textureLoad(shadow_maps, c10, i32(index), 0),
            textureLoad(shadow_maps, c01, i32(index), 0),
            textureLoad(shadow_maps, c11, i32(index), 0));
    }
    let lit = select(vec4(0.0), vec4(1.0), vec4(compare_depth) >= depths);
    return mix(mix(lit.x, lit.y, frac.x), mix(lit.z, lit.w, frac.x), frac.y);
}
fn forward_air_terrain_visibility(point: vec3<f32>, depth: f32) -> f32 {
    let choice = sun_cascade_choice(shadows.profile, shadows.cascade_metrics[0].x, depth);
    if choice.fade >= 1.0 { return 1.0; }
    var value = forward_air_cascade(choice.layer, point);
    if choice.blend > 0.0 {
        value = mix(value, forward_air_cascade(choice.layer + 1u, point), choice.blend);
    }
    return mix(value, 1.0, choice.fade);
}\n"
    };
    // Cloud and fog optical depth are already applied once when integrating U(z) in
    // view_volume.wgsl (cloud_vis on dry air, ground_medium's tau on medium.y).
    // Resolve only terrain visibility along [0, d] here, matching volume_medium_visibility.
    let visibility = if cloud.ground() {
        "fn forward_air_sun_visibility(point: vec3<f32>, depth: f32) -> f32 {
    let band = ground_band_sample(point);
    if band.z >= 1.0 && band.y == 0.0 { return 0.0; }
    let local = forward_air_terrain_visibility(point, depth);
    return mix(local, min(local, band.y), band.z);
}\n"
    } else {
        "fn forward_air_sun_visibility(point: vec3<f32>, depth: f32) -> f32 {
    return forward_air_terrain_visibility(point, depth);
}\n"
    };
    let mapped = sun == crate::capabilities::SunShadowMethod::Maps;
    format!(
        "{terrain}{visibility}const VOLUME_MAPPED_SUN = {mapped};\n{}",
        wgsl!("atmosphere/volume_forward_resolve.wgsl")
    )
}

pub(crate) fn source(
    cascades: bool,
    cloud: CloudVariant,
    medium_grid: Option<DepthGrid>,
    near: u32,
) -> String {
    let medium = medium_grid.is_some();
    let exchange = if cloud.gpu() {
        concat!(
            wgsl!("environment_light.wgsl"),
            wgsl!("atmosphere/volume_sky_light.wgsl")
        )
    } else {
        "fn volume_sky_light() -> vec2<f32> { return vec2(0.0); }
         fn volume_sky_cover(world_y: f32) -> f32 { return 0.0; }"
    };
    let ground = cloud.ground();
    let cascade = if cascades {
        concat!(
            wgsl!("records/shadow_cascades.wgsl"),
            wgsl!("atmosphere/volume_cascade.wgsl")
        )
    } else {
        "fn volume_terrain_visibility(point: vec3<f32>, depth: f32) -> f32 { return 1.0; }
         fn volume_cascade_fade(depth: f32) -> f32 { return 1.0; }"
    };
    let cloud = if cloud.present() {
        let source = cloud.sampling_source();
        let direction = if cloud.gpu() {
            "cloud_field.path_border.xyz"
        } else {
            "aerial_frame.sun_lux.xyz"
        };
        let hits_band = if ground {
            "fn volume_cloud_hits_band(p0: vec2<f32>, p1: vec2<f32>) -> bool {\n\
                 return all(max(p0, p1) > ground_band_mapping.region.xy)\n\
                     && all(min(p0, p1) < ground_band_mapping.region.zw);\n\
             }"
        } else {
            "fn volume_cloud_hits_band(p0: vec2<f32>, p1: vec2<f32>) -> bool { return false; }"
        };
        format!(
            "@group(1) @binding(3) var<uniform> aerial_frame: Atmosphere;\n\
             @group(1) @binding(4) var aerial_sampler: sampler;\n{source}\n\
             fn volume_cloud_path() -> vec3<f32> {{\n\
                 if !cloud_path_supported() {{ return vec3(0.0); }}\n\
                 return {direction};\n\
             }}\n{hits_band}\n{}",
            wgsl!("atmosphere/volume_cloud_segment.wgsl")
        )
    } else {
        "fn volume_cloud_projection(direction: vec3<f32>) -> f32 { return -1.0; }\n\
         fn volume_cloud_visibility(eye: vec3<f32>, direction: vec3<f32>,\n\
             projection: f32, start: f32, end: f32) -> f32 { return 1.0; }"
            .to_owned()
    };
    let medium_code = if medium {
        wgsl!("atmosphere/volume_medium.wgsl")
    } else {
        "fn medium_cell(xy: vec2<i32>, layer: u32, reproj: VolumeReproj) -> vec4<f32> { return vec4(0.0); }"
    };
    let surface = if ground {
        "fn volume_ground_visibility(point: vec3<f32>, depth: f32) -> f32 {
            let band = ground_band_sample(point);
            return mix(1.0, band.y, band.z * volume_cascade_fade(depth));
        }
         fn volume_medium_visibility(point: vec3<f32>, depth: f32) -> f32 {
            let band = ground_band_sample(point);
            // A band cell can straddle the crest. Resolve foreground
            // blockers at cascade resolution while retaining distant
            // terrain outside the shadow maps. Both estimate visibility
            // of the same Sun, so use one bound, never their product.
            if band.z >= 1.0 && band.y == 0.0 { return 0.0; }
            let local = volume_terrain_visibility(point, depth);
            return mix(local, min(local, band.y), band.z);
        }"
    } else {
        "fn volume_ground_visibility(point: vec3<f32>, depth: f32) -> f32 { return 1.0; }
         fn volume_medium_visibility(point: vec3<f32>, depth: f32) -> f32 {
            return volume_terrain_visibility(point, depth);
        }"
    };
    format!(
        "{}\n{}{}\n{cascade}\n{cloud}\n{exchange}\n{surface}\nconst VOLUME_HAS_MEDIUM = {medium};\n{medium_code}",
        super::transport::aerial_source(wgsl!("atmosphere/view_volume.wgsl")),
        wgsl!("atmosphere/volume_history.wgsl"),
        medium_grid.unwrap_or(DepthGrid::Quadratic).source(near),
    )
}
