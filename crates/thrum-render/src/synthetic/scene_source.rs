//! Composition of the prepared scene's forward shader source, the text a
//! [`crate::contribution::SceneSurface`] lends to contributions.

use std::fmt::Write as _;

use super::air_shadow;
use crate::atmosphere::overlay::{self, Lighting};
use crate::capabilities::{
    AmbientOcclusionMethod, LampShadowMethod, ShadowSelection, SunShadowMethod,
};
use crate::shaders::wgsl;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SunShadows {
    Disabled,
    Enabled,
}

impl From<bool> for SunShadows {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// Main views use angular coverage in the distant cascade. A secondary view
/// has one local cascade and never reaches the distant-cascade operation.
/// Browser WebGPU uses scalar depth lookup and accumulation.
#[derive(Clone, Copy)]
pub(crate) enum MappedSunFilter {
    LocalGather,
    LocalScalar,
    WideGather,
    WideScalar,
    TerrainGather,
    TerrainScalar,
}

impl MappedSunFilter {
    pub(super) fn for_main_view(backend: wgpu::Backend, terrain_aperture: bool) -> Self {
        match (backend == wgpu::Backend::BrowserWebGpu, terrain_aperture) {
            (false, false) => Self::WideGather,
            (true, false) => Self::WideScalar,
            (false, true) => Self::TerrainGather,
            (true, true) => Self::TerrainScalar,
        }
    }

    pub(super) fn for_secondary_view(backend: wgpu::Backend) -> Self {
        if backend == wgpu::Backend::BrowserWebGpu {
            Self::LocalScalar
        } else {
            Self::LocalGather
        }
    }
}

/// Prepare one coherent forward source, shader module and entry selection.
pub(super) fn prepare(
    device: &crate::runtime::DeviceSite,
    atmosphere: crate::shaders::AtmosphereVariant,
    weather: super::forward::Weather,
    wetness: Option<&'static str>,
    sun_path: Option<&'static str>,
    shadowed: SunShadows,
    selection: ShadowSelection,
    mapped_sun: MappedSunFilter,
    (soft_sun, occlusion, bounce, probes, translucent, reflections, laid, rain): (
        bool,
        Option<AmbientOcclusionMethod>,
        bool,
        bool,
        bool,
        bool,
        bool,
        bool,
    ),
    fail_pipeline: bool,
    lighting: Option<&crate::atmosphere::AtmospherePrepared>,
) -> (
    String,
    crate::runtime::PipelineInput<wgpu::ShaderModule>,
    &'static str,
) {
    let variant = crate::shaders::SceneVariant {
        lighting: lighting.map_or(
            Lighting::Clear,
            crate::atmosphere::AtmospherePrepared::overlay_lighting,
        ),
        atmosphere,
        cloud: weather.cloud,
        charts: weather.charts,
        wetness,
        sun_path,
        shadows: shadowed,
        mapped_sun,
        sun: selection.sun,
        lamps: selection.lamps,
        soft_sun,
        occlusion,
        bounce,
        probes,
        translucent,
        reflections,
        laid,
        rain,
    };
    let (source, module) = crate::shaders::Shader::Scene(variant).compile_with_source(
        device,
        "prepared synthetic shader ABI2",
        fail_pipeline,
    );
    let source = variant.contributed(crate::shaders::Shader::Scene, source);
    let entry = match shadowed {
        SunShadows::Enabled => "shadowed_fragment",
        SunShadows::Disabled => "fragment",
    };
    (source, module, entry)
}

fn traced(
    mut source: String,
    shadowed: SunShadows,
    selection: ShadowSelection,
    soft_sun: bool,
) -> String {
    let sun = shadowed == SunShadows::Enabled && selection.sun == SunShadowMethod::Traced;
    if sun {
        let start = source.find("fn sun_visibility(").expect("Sun operation");
        let end = start
            + source[start..]
                .find("// Within a few degrees")
                .expect("end of Sun operation");
        let hard = wgsl!("synthetic/raytrace/sun.wgsl");
        if soft_sun {
            source.replace_range(
                start..end,
                &format!(
                    "{hard}\n{}\n{}",
                    wgsl!("synthetic/raytrace/soft_common.wgsl"),
                    wgsl!("synthetic/raytrace/soft_forward.wgsl")
                ),
            );
        } else {
            source.replace_range(start..end, &format!("{hard}\nconst SUN_SEARCH_HAS_SLOPES: bool = false;\nfn sun_visibility(input: VertexOutput, receiver: ShadowReceiver) -> f32 {{ return hard_sun_visibility(input, receiver); }}\n"));
        }
        source = source.replace(
            "dpdx(input.world_position),\n        dpdy(input.world_position),normalize(input.normal)",
            "dpdx(input.shadow_surface.xyz),\n        dpdy(input.shadow_surface.xyz),normalize(input.normal)",
        );
        source = source.replace(
            "@location(6) current_clip: vec4<f32>,",
            "@location(6) current_clip: vec4<f32>,\n    @location(7) shadow_surface: vec4<f32>,",
        );
        source = source.replace(
            "output.uv = vertex.b.zw;",
            "output.shadow_surface = shadow_tangent_surface(model, local, output.normal);\n    output.uv = vertex.b.zw;",
        );
    }
    if let Some(method) = selection.lamps {
        source = lamp_shadowed(&source, method);
    }
    if sun {
        source = format!(
            "enable wgpu_ray_query;\n{source}\n{}",
            wgsl!("synthetic/raytrace/shadows.wgsl"),
        );
    }
    source
}

/// Let the weather wet, snow, frost, freeze, and flash a surface before and during lighting.
fn rained(source: &str) -> String {
    let mut wetted = source.to_owned();
    let facing = "    var n = select(shading_normal, -shading_normal, scene_two_sided_material && !front_facing);\n";
    let touched = format!(
        "{facing}{}",
        wgsl!(@bytes "synthetic/forward/rain_surface.wgsl")
    );
    for (from, to) in [
        ("    let surface_base =", "    var surface_base ="),
        ("    let metalness =", "    var metalness ="),
        (
            "    let roughness = material",
            "    var roughness = material",
        ),
        (facing, touched.as_str()),
    ] {
        // Ground that stays dry in a storm looks plausible, so a line that no longer fits is an error.
        let parts: Vec<_> = wetted.split(from).collect();
        assert!(parts.len() > 1, "the light step has no place for `{to}`");
        wetted = parts.join(to);
    }
    wetted.push_str(wgsl!("synthetic/forward/rain_rings.wgsl"));
    wetted.push_str(wgsl!("synthetic/forward/rain.wgsl"));
    wetted
}

/// Add weather lighting (snow subsurface wrap, snow sparkles, HDR lightning flash) onto `sun`
/// after `traced` and `compose_translucent` so opaque, thin-translucent, and terrain shaders share
/// identical cloud-shadow gating and hardware ray-traced lightning visibility (with portable
/// fallback), while caching `sun_irradiance(input.world_position)` once.
fn rained_light(source: &str) -> String {
    let mut out = source.to_owned();
    for (from, to) in [
        (
            "    let sun = direct_brdf",
            "    let cached_sun_irradiance = sun_irradiance(input.world_position);\n    let sun = direct_brdf",
        ),
        (
            "sun_irradiance(input.world_position)*",
            "cached_sun_irradiance*",
        ),
        (
            "        sun, material.emissive_cutoff.rgb",
            "        sun + weather_extra_light(input.world_position, rain_facing, surface_base, metalness, roughness, n, v, rained.snow, sun_factor, cached_sun_irradiance), material.emissive_cutoff.rgb",
        ),
    ] {
        let parts: Vec<_> = out.split(from).collect();
        assert_eq!(
            parts.len(),
            2,
            "the light step expected exactly one `{from}` for `{to}`"
        );
        out = parts.join(to);
    }
    let local_cloud = if out.contains("fn cloud_factor(") {
        "fn weather_local_cloud(at: vec3<f32>) -> f32 { return cloud_factor(at); }\n"
    } else {
        "fn weather_local_cloud(at: vec3<f32>) -> f32 { return 1.0; }\n"
    };
    let flash_rays = if out.contains("fn shadow_ray_blocked(") {
        "fn weather_flash_hash(at: vec3<f32>) -> vec2<f32> {
    let a = fract(sin(dot(at, vec3(127.1, 311.7, 74.7))) * 43758.5453);
    let b = fract(sin(dot(at, vec3(269.5, 183.3, 246.1))) * 43758.5453);
    return vec2(a, b);
}
fn weather_flash_vis(at: vec3<f32>, facing: vec3<f32>, l_flash: vec3<f32>, dist: f32, sky_fill: f32) -> f32 {
    let origin = shadow_ray_origin(at, facing);
    let max_d = clamp(dist, 0.1, 220.0);
    // Wide-open outdoor terrain/water needs only 1 crisp ray toward the bolt (cutting outdoor
    // flash-frame RT rays in half), while sheltered/indoor surfaces trace 4 jittered taps across
    // the vertical plasma column (~3.5 deg span) for soft penumbra across window mullions.
    if sky_fill > 0.70 {
        return select(1.0, 0.0, shadow_ray_blocked(origin, l_flash, max_d));
    }
    let h = weather_flash_hash(at);
    let side = normalize(cross(l_flash, vec3(0.0, 1.0, 0.0)) + vec3(1e-4, 0.0, 0.0));
    let up_c = cross(side, l_flash);
    var lit = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let u = (f32(k) + h.x) * 0.25 - 0.5;
        let v = (fract(h.y + f32(k) * 0.61803399) - 0.5);
        let tap_dir = normalize(l_flash + up_c * (u * 0.068) + side * (v * 0.044));
        lit += select(1.0, 0.0, shadow_ray_blocked(origin, tap_dir, max_d));
    }
    return lit * 0.25;
}
fn weather_flash_sky_fill(at: vec3<f32>, facing: vec3<f32>, l_flash: vec3<f32>) -> f32 {
    let origin = shadow_ray_origin(at, facing);
    let h = weather_flash_hash(at);
    let up_ref = select(vec3(0.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), abs(facing.y) > 0.9);
    let tangent = normalize(cross(facing, up_ref));
    let bitangent = cross(facing, tangent);
    let bolt_horiz = vec3(l_flash.x, 0.0, l_flash.z);
    let bolt_len = length(bolt_horiz);
    let bolt_az = select(vec3(0.0, 0.0, 1.0), bolt_horiz / max(bolt_len, 1e-4), bolt_len > 1e-4);
    let sky_bias = normalize(vec3(0.0, 0.72, 0.0) + bolt_az * 0.48);
    let phi_off = h.x * 6.2831853;
    if facing.y < -0.25 {
        // 3 rotated downward-then-sky rays wash the ceiling softly from lit floor & windows
        // with zero fixed-angle stencil stripes and zero persistent probe ghosting.
        var bounce_open = 0.0;
        for (var i = 0u; i < 3u; i++) {
            let u = (f32(i) + h.y) / 3.0;
            let phi = f32(i) * 2.0943951 + phi_off;
            let cos_t = mix(0.24, 0.68, u);
            let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
            let dir = normalize((cos(phi) * tangent + sin(phi) * bitangent) * sin_t + facing * cos_t);
            let hit = closest_shadow_hit(origin, dir, 24.0);
            if hit.kind == RAY_QUERY_INTERSECTION_NONE {
                bounce_open += 1.0;
            } else {
                let bounce_at = origin + dir * max(hit.t - 0.06, hit.t * 0.5);
                let jitter_sky = normalize(
                    sky_bias + vec3((fract(h.x + f32(i) * 0.37) - 0.5) * 0.55, 0.15, (fract(h.y + f32(i) * 0.53) - 0.5) * 0.55)
                );
                bounce_open += select(0.65, 0.0, shadow_ray_blocked(bounce_at, jitter_sky, 28.0));
            }
        }
        return bounce_open / 3.0;
    }
    // 4 per-pixel rotated Fibonacci hemisphere rays: silky-smooth window-aperture storm fill
    // on walls and floors with low flash-frame RT cost and zero cost on non-flash frames.
    var open = 0.0;
    let bias_w = clamp(dot(facing, sky_bias), 0.0, 1.0) * 0.24;
    for (var i = 0u; i < 4u; i++) {
        let u = (f32(i) + h.y) * 0.25;
        let phi = f32(i) * 2.3999632 + phi_off;
        let cos_t = mix(0.24, 0.88, u);
        let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
        var dir = (cos(phi) * tangent + sin(phi) * bitangent) * sin_t + facing * cos_t;
        dir = normalize(mix(dir, sky_bias, bias_w) + vec3(0.0, 0.20 * (1.0 - abs(facing.y)), 0.0));
        if dot(dir, facing) < 0.16 {
            dir = normalize(dir + facing * (0.20 - dot(dir, facing)));
        }
        open += select(1.0, 0.0, shadow_ray_blocked(origin, dir, 24.0));
    }
    return open * 0.25;
}
"
    } else {
        "fn weather_flash_vis(at: vec3<f32>, facing: vec3<f32>, l_flash: vec3<f32>, dist: f32, sky_fill: f32) -> f32 {
    return mix(0.08, 1.0, rain_reach_ex(at, facing, false).open);
}
fn weather_flash_sky_fill(at: vec3<f32>, facing: vec3<f32>, l_flash: vec3<f32>) -> f32 {
    return rain_reach_ex(at, facing, false).open;
}
"
    };
    out.push('\n');
    out.push_str(local_cloud);
    out.push_str(flash_rays);
    out.push_str(wgsl!("synthetic/forward/weather_light.wgsl"));
    out
}

/// Ask the lamps' maps how much of each lamp's light arrives. A lamp behind the surface lights nothing, and is not
/// asked about: `compose_translucent` asks about it after all for what light shines through.
fn lamp_shadowed(source: &str, method: LampShadowMethod) -> String {
    let mut shadowed = source.to_owned();
    for (from, to) in [
        (
            "        let irradiance = local_irradiance(source,displacement,distance_squared);",
            "        let arrives = local_irradiance(source,displacement,distance_squared);
        let unasked = own || dot(n,l) <= 0.0;
        let irradiance = arrives*lamp_seen(select(lamp,256u,unasked),world_position,geometric_normal,arrives);",
        ),
        (
            "n: vec3<f32>, v: vec3<f32>, world_position: vec3<f32>, screen_position: vec4<f32>)",
            "n: vec3<f32>, v: vec3<f32>, world_position: vec3<f32>, screen_position: vec4<f32>, geometric_normal: vec3<f32>)",
        ),
        (
            "n,v,input.world_position,input.position)",
            "n,v,input.world_position,input.position,normalize(input.normal))",
        ),
    ] {
        // Lamps that shine through walls look plausible, so a lookup that no longer fits is an error.
        assert!(shadowed.contains(from), "the lamp loop has no place for `{to}`");
        shadowed = shadowed.replace(from, to);
    }
    shadowed.push_str(wgsl!("synthetic/lamp_shadows/map.wgsl"));
    shadowed.push_str(wgsl!("synthetic/lamp_shadows/seen.wgsl"));
    shadowed.push_str(match method {
        LampShadowMethod::Traced => wgsl!("synthetic/lamp_shadows/seen_image.wgsl"),
        LampShadowMethod::Drawn => wgsl!("synthetic/lamp_shadows/seen_buffer.wgsl"),
    });
    shadowed
}

/// Both main and secondary views consume the provider's selected mapping layout.
pub(super) fn cloud_variant(
    source: String,
    variant: crate::shaders::CloudVariant,
    charts: overlay::ChartBindings,
) -> String {
    if variant.gpu() || variant.ground() {
        source.replace(
            crate::atmosphere::CLOUD_SHADER_SOURCE,
            &variant.forward_source(charts),
        )
    } else {
        source
    }
}

fn apply_providers(source: String, cloud: bool, shadowed: SunShadows) -> String {
    // Resource reflection precedes backend constant folding. A false argument
    // to shade() must not make an unshadowed entry require absent Sun bindings.
    let source = if shadowed == SunShadows::Enabled {
        source
    } else {
        // The decision to look for a shadow reads snow cover from the same
        // uniforms. Leave out the decision along with the lookup.
        source.replace(
            wgsl!(@bytes "synthetic/forward/default_sun.wgsl"),
            "    var sun_factor = 1.0;\n    let submerged = false;\n",
        )
    };
    if !cloud {
        return source;
    }
    let direct = "sun_irradiance(input.world_position)*sun_factor";
    // Ground that clouds do not shade looks plausible, so a line that no longer fits is an error.
    assert!(
        source.contains(direct),
        "the light step has no place for the clouds' shade"
    );
    let shaded = source.replace(
        direct,
        "sun_irradiance(input.world_position)*sun_factor*cloud_factor(input.world_position)",
    );
    format!("{shaded}\n{}", crate::atmosphere::CLOUD_SHADER_SOURCE)
}

/// The forward WGSL for a scene with or without the atmosphere and its aerial shadow.
pub(super) fn compose(atmosphere: bool, air_shadow: bool, ambient: bool) -> String {
    compose_with_lighting(atmosphere, air_shadow, ambient, Lighting::Clear)
}

fn compose_with_lighting(
    atmosphere: bool,
    air_shadow: bool,
    ambient: bool,
    lighting: Lighting,
) -> String {
    compose_aerial(
        atmosphere,
        &air_shadow::aerial_source(atmosphere, air_shadow, lighting),
        surface_source(ambient, None),
        lighting,
    )
}

pub(super) fn surface_source(ambient: bool, sun_path: Option<SunShadows>) -> &'static str {
    match (ambient, sun_path) {
        (false, None) => wgsl!("synthetic.wgsl"),
        (true, None) => wgsl!(@ambient_opaque_forward),
        (false, Some(SunShadows::Disabled)) => wgsl!(@sun_path_opaque_forward
            wgsl!(@bytes "synthetic/forward/water_sun_unshadowed.wgsl"), default),
        (false, Some(SunShadows::Enabled)) => wgsl!(@sun_path_opaque_forward
            wgsl!(@bytes "synthetic/forward/water_sun.wgsl"), default),
        (true, Some(SunShadows::Disabled)) => wgsl!(@sun_path_opaque_forward
            wgsl!(@bytes "synthetic/forward/water_sun_unshadowed.wgsl"), ambient),
        (true, Some(SunShadows::Enabled)) => wgsl!(@sun_path_opaque_forward
            wgsl!(@bytes "synthetic/forward/water_sun.wgsl"), ambient),
    }
}

fn compose_aerial(atmosphere: bool, aerial: &str, surface: &str, lighting: Lighting) -> String {
    let environment = if atmosphere {
        format!(
            "{}\n{}\n{}",
            wgsl!("atmosphere/geometry.wgsl"),
            wgsl!("synthetic_sun.wgsl"),
            overlay::forward_environment(lighting, false)
        )
    } else {
        String::new()
    };
    format!(
        "{}{}\n{}\n{}",
        concat!(
            wgsl!("atmosphere/storage.wgsl"),
            "\n",
            wgsl!("atmosphere/brdf.wgsl"),
            "\n",
            wgsl!("atmosphere/irradiance.wgsl"),
            "\n",
            wgsl!("directional_light.wgsl"),
            "\n",
            wgsl!("environment_light.wgsl"),
            "\n"
        ),
        surface,
        aerial,
        environment
    )
}

/// A view changes only the decoder's ray origin/distance. The main source is
/// assembled as before, and no view declarations add text to that source.
pub(super) fn secondary(
    atmosphere: bool,
    shadowed_air: bool,
    cloud: bool,
    shadows: SunShadows,
) -> String {
    secondary_with_lighting(
        atmosphere,
        shadowed_air,
        cloud,
        shadows,
        Lighting::Clear,
        surface_source(false, None),
    )
}

pub(super) fn secondary_with_lighting(
    atmosphere: bool,
    shadowed_air: bool,
    cloud: bool,
    shadows: SunShadows,
    lighting: Lighting,
    surface: &str,
) -> String {
    let aerial = match (atmosphere, shadowed_air) {
        (true, true) => concat!(
            wgsl!("synthetic_aerial.wgsl"),
            "\n",
            wgsl!("synthetic_aerial_visibility.wgsl"),
            "\n",
            wgsl!("synthetic/secondary/aerial_ray.wgsl"),
            "\n",
            wgsl!("synthetic/secondary/aerial_shadowed.wgsl")
        ),
        (true, false) => concat!(
            wgsl!("synthetic_aerial.wgsl"),
            "\n",
            wgsl!("synthetic/secondary/aerial_ray.wgsl"),
            "\n",
            wgsl!("synthetic/secondary/aerial_clear.wgsl")
        ),
        _ => wgsl!("synthetic_plain.wgsl"),
    };
    let cloudy_aerial;
    let aerial = if lighting == Lighting::OverlayAndHaze {
        let common = overlay::aerial_source(lighting);
        cloudy_aerial = if shadowed_air {
            format!(
                "{common}\n{}\n{}\n{}",
                wgsl!("synthetic_aerial_visibility.wgsl"),
                wgsl!("synthetic/secondary/aerial_ray.wgsl"),
                wgsl!("synthetic/secondary/aerial_shadowed.wgsl")
            )
        } else {
            format!(
                "{common}\n{}\n{}",
                wgsl!("synthetic/secondary/aerial_ray.wgsl"),
                wgsl!("synthetic/secondary/aerial_clear.wgsl")
            )
        };
        &cloudy_aerial
    } else {
        aerial
    };
    let source = apply_providers(
        compose_aerial(atmosphere, aerial, surface, lighting),
        cloud,
        shadows,
    );
    if shadows == SunShadows::Enabled {
        // Cascades are view-local; only the distant top-down height layer is
        // sampled from the scene's array. Keep the default source untouched.
        format!(
            "{}\n@group(0) @binding(7) var scene_height_maps: texture_depth_2d_array;",
            source.replace(
                "textureLoad(shadow_maps,texel_index,",
                "textureLoad(scene_height_maps,texel_index,"
            )
        )
    } else {
        source
    }
}

/// Each opaque draw consumes the same prepared source.
pub(super) fn select_mapped_sun(mut source: String, filter: MappedSunFilter) -> String {
    let scalar = matches!(
        filter,
        MappedSunFilter::LocalScalar | MappedSunFilter::WideScalar | MappedSunFilter::TerrainScalar
    );
    if scalar {
        let start = source.find("fn receiver_gap(").expect("mapped Sun filter");
        let end = start
            + source[start..]
                .find("\n// The first layer owns the projection")
                .expect("mapped Sun filter end");
        source.replace_range(
            start..end,
            wgsl!(@bytes "synthetic/forward/scalar_mapped_sun.wgsl"),
        );
    }
    if matches!(
        filter,
        MappedSunFilter::WideGather
            | MappedSunFilter::WideScalar
            | MappedSunFilter::TerrainGather
            | MappedSunFilter::TerrainScalar
    ) {
        if scalar {
            let contact = source
                .find("// For the minimum footprint")
                .expect("mapped Sun contact filter");
            source.insert_str(
                contact,
                wgsl!(@bytes "synthetic/forward/wide_mapped_sun_scalar.wgsl"),
            );
        }
        let (helpers, tail) = wgsl!(@bytes "synthetic/forward/wide_mapped_sun.wgsl")
            .split_once("// thrum-wide-mapped-sun: cascade tail\n")
            .expect("wide mapped Sun cascade tail");
        let cascade = source
            .find("fn cascade_visibility(")
            .expect("mapped Sun cascade");
        let start = cascade
            + source[cascade..]
                .find("    let far =")
                .expect("remote search");
        let end = start + source[start..].find("\n}").expect("mapped Sun cascade end");
        source.replace_range(start..end, tail.trim_end());
        source.insert_str(cascade, helpers);
    }
    if matches!(
        filter,
        MappedSunFilter::TerrainGather | MappedSunFilter::TerrainScalar
    ) {
        source = terrain_aperture(source);
    }
    source
}

/// Leave the ordinary shader text and its contact path intact. Only the
/// selected distant path and terrain horizon get the wider support, on both
/// depth lookup recipes. The depth bands still partition physical distances.
fn terrain_aperture(mut source: String) -> String {
    source.push_str(wgsl!(@bytes "synthetic/forward/terrain_aperture.wgsl"));
    for (stock, candidate) in [
        (
            "let solar_radius = atan(SUN_TAN_RADIUS);",
            "let solar_radius = atan(SUN_TAN_RADIUS * terrain_shadow_aperture());",
        ),
        (
            "SUN_SEARCH_TEXELS, MAX_WIDE_PENUMBRA_TEXELS);",
            "SUN_SEARCH_TEXELS, MAX_WIDE_PENUMBRA_TEXELS * terrain_shadow_aperture());",
        ),
        (
            "min(radius, support)",
            "min(distant_terrain_footprint(radius), support)",
        ),
        (
            "gap_bound * SUN_TAN_RADIUS / remote.texel_metres);",
            "distant_terrain_footprint(gap_bound * SUN_TAN_RADIUS / remote.texel_metres));",
        ),
    ] {
        let start = source.find(stock).expect("mapped terrain filter hook");
        source.replace_range(start..start + stock.len(), candidate);
    }
    source
}

/// LIGHTING's probe volume: replaces the far-field diffuse product in the one
/// environment evaluation and scales the environment reflection by `open_sky`,
/// so both `indirect_radiance` and `ambient_indirect` (for clear sky and sky overlay)
/// read the same probes once and dim indoor sky reflections.
fn compose_probes(mut source: String, has_environment: bool) -> String {
    source.push('\n');
    source.push_str(&super::probe_volume::read_wgsl(
        1,
        super::probe_volume::FORWARD_SLOTS,
        super::probe_volume::Readers::Quad,
    ));
    let old_irradiance = "fn ambient_irradiance(n: vec3<f32>, world_position: vec3<f32>, pixel_position: vec4<f32>) -> vec3<f32> {\n    return ambient_source(n);\n}";
    let new_irradiance = "fn ambient_irradiance(n: vec3<f32>, world_position: vec3<f32>, pixel_position: vec4<f32>) -> vec3<f32> {\n    let middle = quad_surface(world_position, n, probe_volume.eye.xyz, pixel_position);\n    return probe_irradiance(middle.position, middle.normal, probe_volume.eye.xyz, ambient_source(n));\n}";
    let (head, tail) = source
        .split_once(old_irradiance)
        .expect("probe composition requires ambient_irradiance");
    source = format!("{head}{new_irradiance}{tail}");
    if has_environment {
        // Every environment evaluation (indirect_radiance and ambient_indirect, whether clear sky or
        // overlay) reads the probes once, and scales the environment by the open sky they see.
        let surf_marker =
            "    let diffuse=ao*(1.0-metalness)*base*(vec3(1.0)-ess)*far_field/3.14159265359;";
        let surf_replacement = "    let environment_open_sky=probe_open_sky(far_field,ambient_source(n));\n    let diffuse=ao*(1.0-metalness)*base*(vec3(1.0)-ess)*far_field/3.14159265359;";
        let surf_parts: Vec<&str> = source.split(surf_marker).collect();
        let surf_count = surf_parts.len();
        assert!(
            surf_count > 1,
            "probe composition found no environment_surface diffuse line"
        );
        source = surf_parts.join(surf_replacement);
        // Both the whole of the reflection and what contact leaves of it, or a room has no
        // contact shade.
        let reflections: Vec<&str> = source.split("*environment*ess").collect();
        assert!(
            reflections.len() >= surf_count,
            "probe composition must scale every environment reflection site"
        );
        source = reflections.join("*(environment_open_sky*environment)*ess");
    }
    source
}

/// Weather scenes with ray-traced probe volumes disabled (`bounce(false)`): approximate valley
/// horizon occlusion and realistic lower-hemisphere snow bounce so `Balanced` and `Performance`
/// preserve `Standard` luminance and mood parity at zero texture-fetch cost.
fn compose_weather_ambient(mut source: String, has_environment: bool, shadowed: bool) -> String {
    let snow_expr = if shadowed {
        "clamp(shadows.weather_surface.x, 0.0, 1.0)"
    } else {
        "0.0"
    };
    let _ = write!(
        source,
        "\nfn weather_ambient_scale(n: vec3<f32>) -> f32 {{\n\
         \x20   let up = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);\n\
         \x20   let horizon = mix(0.68, 0.85, up);\n\
         \x20   let snow = {snow_expr};\n\
         \x20   let snow_bounce_fix = mix(1.0, 0.45, snow * (1.0 - up));\n\
         \x20   let cloud = select(\n\
         \x20       0.0,\n\
         \x20       clamp(environment_light.sky_diffuse[4].w, 0.0, 1.0),\n\
         \x20       environment_light.sky_diffuse[2].w != 0.0,\n\
         \x20   );\n\
         \x20   let overcast_valley = mix(1.0, 0.93, snow * cloud);\n\
         \x20   return horizon * snow_bounce_fix * overcast_valley;\n\
         }}\n\
         fn weather_open_sky(far_field: vec3<f32>, sky: vec3<f32>) -> f32 {{\n\
         \x20   let sky_lum = dot(sky, vec3<f32>(0.2126, 0.7152, 0.0722));\n\
         \x20   if sky_lum <= 1e-4 {{ return 1.0; }}\n\
         \x20   return clamp(dot(far_field, vec3<f32>(0.2126, 0.7152, 0.0722)) / sky_lum, 0.0, 1.0);\n\
         }}\n"
    );
    let old_irradiance = "fn ambient_irradiance(n: vec3<f32>, world_position: vec3<f32>, pixel_position: vec4<f32>) -> vec3<f32> {\n    return ambient_source(n);\n}";
    let new_irradiance = "fn ambient_irradiance(n: vec3<f32>, world_position: vec3<f32>, pixel_position: vec4<f32>) -> vec3<f32> {\n    return ambient_source(n) * weather_ambient_scale(n);\n}";
    let (head, tail) = source
        .split_once(old_irradiance)
        .expect("weather ambient composition requires ambient_irradiance");
    source = format!("{head}{new_irradiance}{tail}");
    if has_environment {
        let surf_marker =
            "    let diffuse=ao*(1.0-metalness)*base*(vec3(1.0)-ess)*far_field/3.14159265359;";
        let surf_replacement = "    let environment_open_sky=weather_open_sky(far_field,ambient_source(n));\n    let diffuse=ao*(1.0-metalness)*base*(vec3(1.0)-ess)*far_field/3.14159265359;";
        let surf_parts: Vec<&str> = source.split(surf_marker).collect();
        let surf_count = surf_parts.len();
        assert!(
            surf_count > 1,
            "weather ambient composition found no environment_surface diffuse line"
        );
        source = surf_parts.join(surf_replacement);
        let reflections: Vec<&str> = source.split("*environment*ess").collect();
        assert!(
            reflections.len() >= surf_count,
            "weather ambient composition must scale every environment reflection site"
        );
        source = reflections.join("*(environment_open_sky*environment)*ess");
    }
    source
}

/// LIGHTING's screen-space bounce: one more read in the light step, added to
/// the indirect term and never to the occlusion loss. Only a scene that
/// selects it composes this text.
fn compose_bounce(
    mut source: String,
    ambient: bool,
    occlusion: Option<AmbientOcclusionMethod>,
) -> String {
    if !ambient {
        source.push('\n');
        source.push_str(wgsl!("synthetic/raytrace/ambient_common.wgsl"));
    }
    source.push('\n');
    if occlusion == Some(AmbientOcclusionMethod::ScreenSpace) {
        source.push_str(wgsl!("synthetic/forward/screen_bounce_beside_contact.wgsl"));
    } else {
        source.push_str(wgsl!("synthetic/forward/screen_bounce.wgsl"));
    }
    source
}

pub(crate) fn main_source(variant: crate::shaders::SceneVariant) -> String {
    let atmosphere = variant.atmosphere.present();
    let air_shadow = variant.atmosphere.air_shadow();
    let ambient = variant.occlusion.is_some();
    let path = variant.sun_path.map(|_| variant.shadows);
    let surface = if variant.bounce {
        macro_rules! bounced {
            ($store:ident) => {
                match path {
                    None => wgsl!(@opaque_forward dry, wgsl!(@bytes "synthetic/forward/default_sun.wgsl"), $store),
                    Some(SunShadows::Disabled) => wgsl!(@opaque_forward wet, wgsl!(@bytes "synthetic/forward/water_sun_unshadowed.wgsl"), $store),
                    Some(SunShadows::Enabled) => wgsl!(@opaque_forward wet, wgsl!(@bytes "synthetic/forward/water_sun.wgsl"), $store),
                }
            };
        }
        if ambient {
            bounced!(contact)
        } else {
            bounced!(lit)
        }
    } else {
        surface_source(ambient, path)
    };
    let source = if let crate::shaders::AtmosphereVariant::ViewVolume(grid) = variant.atmosphere {
        let resolve = if variant.shadows == SunShadows::Enabled {
            crate::atmosphere::gpu::view_volume::forward_resolve_source(
                variant.mapped_sun,
                variant.sun,
                variant.cloud,
            )
        } else {
            wgsl!("synthetic_aerial_clear.wgsl").to_owned()
        };
        let aerial = format!(
            "{}{resolve}",
            crate::atmosphere::gpu::view_volume::aerial_source(grid),
        );
        compose_aerial(true, &aerial, surface, variant.lighting)
    } else if !variant.bounce && variant.sun_path.is_none() && variant.lighting == Lighting::Clear {
        compose(atmosphere, air_shadow, ambient)
    } else {
        compose_aerial(
            atmosphere,
            &air_shadow::aerial_source(atmosphere, air_shadow, variant.lighting),
            surface,
            variant.lighting,
        )
    };
    let source = select_mapped_sun(source, variant.mapped_sun);
    let source = apply_providers(source, variant.cloud.present(), variant.shadows);
    let source = if ambient {
        let (closure, transmission) = if atmosphere {
            (
                overlay::forward_environment(variant.lighting, true),
                wgsl!("synthetic/forward/ambient_transmission.wgsl"),
            )
        } else {
            (
                wgsl!(@bytes "synthetic/raytrace/ambient_plain.wgsl"),
                "fn ambient_transmission(world_position: vec3<f32>, pixel: vec4<f32>) -> vec3<f32> { return vec3(1.0); }\n",
            )
        };
        format!(
            "{source}\nconst AMBIENT_SHADOWED_AIR: bool = {air_shadow};\n{transmission}\n{closure}{}{}{}{}{}",
            wgsl!("synthetic/forward/ambient_output.wgsl"),
            wgsl!("synthetic/raytrace/ambient_common.wgsl"),
            wgsl!("synthetic/raytrace/ambient_forward.wgsl"),
            if variant.bounce && variant.occlusion == Some(AmbientOcclusionMethod::ScreenSpace) {
                ""
            } else {
                "fn contact_tap(at: vec2<i32>, weight: f32) {}\n"
            },
            if variant.occlusion == Some(AmbientOcclusionMethod::Traced) {
                wgsl!("synthetic/raytrace/ambient_receiver.wgsl")
            } else {
                ""
            },
        )
    } else {
        source
    };
    let source = if variant.bounce {
        compose_bounce(source, ambient, variant.occlusion)
    } else {
        source
    };
    let source = if variant.probes {
        compose_probes(
            source,
            !matches!(
                variant.atmosphere,
                crate::shaders::AtmosphereVariant::Absent
            ),
        )
    } else {
        source
    };
    let weather_ambient = !variant.probes && variant.rain;
    let source = if variant.rain {
        rained(&source)
    } else {
        source
    };
    let source = if weather_ambient {
        compose_weather_ambient(
            source,
            !matches!(
                variant.atmosphere,
                crate::shaders::AtmosphereVariant::Absent
            ),
            variant.shadows == SunShadows::Enabled,
        )
    } else {
        source
    };
    let source = if variant.reflections {
        super::screen_reflection::compose_reflections(
            source,
            !matches!(
                variant.atmosphere,
                crate::shaders::AtmosphereVariant::Absent
            ),
            ambient,
            variant.probes || weather_ambient,
            variant.charts,
        )
    } else {
        source
    };
    let source = cloud_variant(source, variant.cloud, variant.charts);
    let source = crate::wetness::compose(source, variant.wetness);
    let source = crate::sun_path::compose(
        source,
        variant.sun_path,
        variant.shadows == SunShadows::Enabled,
        matches!(
            variant.atmosphere,
            crate::shaders::AtmosphereVariant::ViewVolume(_)
        ),
        variant.charts,
    );
    let source = if variant.lighting == Lighting::Clear {
        source
    } else {
        variant.charts.source(&source, 1)
    };
    let source = traced(
        source,
        variant.shadows,
        ShadowSelection {
            sun: variant.sun,
            lamps: variant.lamps,
            ..ShadowSelection::default()
        },
        variant.soft_sun,
    );
    let source = if variant.translucent {
        super::translucent::compose_translucent(source)
    } else {
        source
    };
    let source = if variant.rain {
        // When hardware traced lamp shadows already bind `scene_structure` at group 1 binding 15
        // (the default `Look::standard()` path on RT hardware even when Sun shadows use maps or
        // the Sun is below the horizon), expose `shadows.wgsl` so lightning shafts and storm-sky
        // aperture fill use hardware ray queries instead of falling back to the rain heightmap.
        let source = if variant.lamps == Some(LampShadowMethod::Traced)
            && !source.contains("fn shadow_ray_blocked(")
        {
            let enable = if source.starts_with("enable wgpu_ray_query;") {
                ""
            } else {
                "enable wgpu_ray_query;\n"
            };
            format!(
                "{enable}{source}\n{}",
                wgsl!("synthetic/raytrace/shadows.wgsl")
            )
        } else {
            source
        };
        rained_light(&source)
    } else {
        source
    };
    variant.laid(source, false)
}

/// A forward source with the scene's light as operations for a draw over the finished picture, by what
/// the scene has: Sun shadows, clouds that shade the ground, and light that bounces. A particle is lit in
/// its vertices and a mark only where it lies, so nothing there shares its work with a neighbour.
pub(crate) fn late(forward: &str, shadowed: bool, cloud: bool) -> String {
    let (before, after) = forward
        .split_once(wgsl!("synthetic/forward/quad.wgsl"))
        .expect("the light step holds what quads share");
    let alone = wgsl!("synthetic/forward/quad_alone.wgsl");
    let probes = forward.contains("fn probe_irradiance(");
    let weather_ambient = !probes && forward.contains("fn weather_ambient_scale(");
    let point_sun = if shadowed && !forward.contains("fn point_sun_visibility(") {
        wgsl!("synthetic/forward/point_sun.wgsl")
    } else {
        ""
    };
    let given =
        |has: bool, value: &'static str, without: &'static str| if has { value } else { without };
    let far_light = if probes {
        "probe_irradiance(at, normal, probe_volume.eye.xyz, sky)"
    } else if weather_ambient {
        "sky * weather_ambient_scale(normal)"
    } else {
        "sky"
    };
    format!(
        "{before}{alone}{after}\n{point_sun}
fn late_sun_seen(input: VertexOutput, receiver: ShadowReceiver) -> f32 {{ return {}; }}
fn late_point_seen(at: vec3<f32>) -> f32 {{ return {}; }}
fn late_cloud(at: vec3<f32>) -> f32 {{ return {}; }}
fn late_far_light(at: vec3<f32>, normal: vec3<f32>, sky: vec3<f32>) -> vec3<f32> {{ return {}; }}
{}",
        given(shadowed, "sun_visibility(input, receiver)", "1.0"),
        given(shadowed, "point_sun_visibility(at)", "1.0"),
        given(cloud, "cloud_factor(at)", "1.0"),
        far_light,
        wgsl!("synthetic/forward/late_light.wgsl"),
    )
}

#[cfg(test)]
mod tests {
    use super::{SunShadows, apply_providers, compose};
    use crate::contribution::{HookPointError, material_hook_point};

    #[test]
    fn a_late_draw_reads_the_light_of_every_scene() {
        use crate::shaders::{AtmosphereVariant, CloudVariant, Shader, light_variants};
        use wgpu::naga;

        let mut scenes = light_variants().to_vec();
        for (shadows, bounce, reflections, translucent) in [
            (SunShadows::Enabled, true, false, false),
            (SunShadows::Enabled, true, true, true),
            (SunShadows::Disabled, false, false, false),
        ] {
            let mut scene = light_variants()[0];
            (scene.shadows, scene.reflections) = (shadows, reflections);
            (scene.bounce, scene.probes, scene.translucent) = (bounce, bounce, translucent);
            if shadows == SunShadows::Disabled {
                (scene.atmosphere, scene.cloud) = (AtmosphereVariant::Clear, CloudVariant::Absent);
            }
            scenes.push(scene);
        }
        for (at, scene) in scenes.into_iter().enumerate() {
            let shadowed = scene.shadows == SunShadows::Enabled;
            let cloud = !matches!(scene.cloud, CloudVariant::Absent);
            // What hangs in the air is lit in its vertices, where no pixel has a neighbour to share with.
            let late = format!(
                "{}
                @vertex fn hangs(@builtin(vertex_index) at: u32) -> @builtin(position) vec4<f32> {{
                    return vec4(late_ambient(vec3(f32(at)), vec3(0.0, 1.0, 0.0), 1.0), 1.0);
                }}",
                super::late(&Shader::Scene(scene).source(), shadowed, cloud)
            );
            let module = naga::front::wgsl::parse_str(&late)
                .unwrap_or_else(|error| panic!("{at}: {}", error.emit_to_string(&late)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap_or_else(|error| panic!("{at}: {error:?}"));
        }
    }

    #[test]
    fn terrain_aperture_is_a_prepared_distant_filter_on_both_recipes() {
        use super::{MappedSunFilter, select_mapped_sun};
        use wgpu::naga;

        for backend in [wgpu::Backend::Metal, wgpu::Backend::BrowserWebGpu] {
            let source = compose(true, true, false);
            let stock = select_mapped_sun(
                source.clone(),
                MappedSunFilter::for_main_view(backend, false),
            );
            assert!(!stock.contains("fn terrain_shadow_aperture("));
            let selected = select_mapped_sun(source, MappedSunFilter::for_main_view(backend, true));
            assert!(selected.contains("atan(SUN_TAN_RADIUS * terrain_shadow_aperture())"));
            assert!(selected.contains("min(distant_terrain_footprint(radius), support)"));
            assert!(
                selected
                    .contains("return contact_filter(layer, receiver, size, lower, upper, phase);")
            );
            let module = naga::front::wgsl::parse_str(&selected)
                .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&selected)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .expect("prepared mapped terrain shader");
        }
    }

    #[test]
    fn traced_forward_sources_validate() {
        use crate::capabilities::{RayStructureSelection, ShadowSelection, SunShadowMethod};
        use wgpu::naga;

        for shadows in [false, true] {
            for (sun, lamps) in [
                (SunShadowMethod::Traced, false),
                (SunShadowMethod::Traced, true),
                (SunShadowMethod::Maps, true),
            ] {
                let shadows = SunShadows::from(shadows);
                let selection =
                    ShadowSelection::resolve(sun, lamps, RayStructureSelection::Enabled);
                let source = super::traced(
                    apply_providers(compose(true, true, false), false, shadows),
                    shadows,
                    selection,
                    sun == SunShadowMethod::Traced,
                );
                let module = naga::front::wgsl::parse_str(&source)
                    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
                naga::valid::Validator::new(
                    naga::valid::ValidationFlags::all(),
                    naga::valid::Capabilities::all(),
                )
                .validate(&module)
                .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
            }
        }
    }

    #[test]
    fn unshadowed_entry_requires_no_sun_bindings() {
        use wgpu::naga;
        for atmosphere in [false, true] {
            for shadowed in [false, true] {
                let source = apply_providers(
                    compose(atmosphere, atmosphere && shadowed, false),
                    false,
                    SunShadows::from(shadowed),
                );
                let module = naga::front::wgsl::parse_str(&source).expect("WGSL");
                let info = naga::valid::Validator::new(
                    naga::valid::ValidationFlags::all(),
                    naga::valid::Capabilities::all(),
                )
                .validate(&module)
                .expect("valid shader");
                let entry = if shadowed {
                    "shadowed_fragment"
                } else {
                    "fragment"
                };
                let entry = module
                    .entry_points
                    .iter()
                    .position(|point| point.name == entry)
                    .expect("entry");
                let mut checked = 0;
                for (handle, global) in module.global_variables.iter() {
                    if global.binding.as_ref().is_some_and(|binding| {
                        binding.group == 0 && matches!(binding.binding, 2 | 3)
                    }) {
                        assert_eq!(!info.get_entry_point(entry)[handle].is_empty(), shadowed);
                        checked += 1;
                    }
                }
                assert_eq!(checked, 2, "positive control includes both Sun resources");
            }
        }
    }

    /// The body of `struct name { .. }` in `source`.
    fn struct_body<'a>(source: &'a str, name: &str) -> &'a str {
        let open = format!("struct {name} {{");
        let start = source.find(&open).expect("struct declared") + open.len();
        let end = start + source[start..].find('}').expect("struct closed");
        &source[start..end]
    }

    /// The byte range inside the braces of the one function whose declaration starts with
    /// `signature`.
    fn function_body(source: &str, signature: &str) -> std::ops::Range<usize> {
        assert_eq!(source.matches(signature).count(), 1, "one `{signature}`");
        let declared = source.find(signature).expect("declared");
        let open = declared + source[declared..].find('{').expect("body opens");
        let mut depth = 0_usize;
        for (offset, byte) in source.bytes().enumerate().skip(open) {
            match byte {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return open + 1..offset;
                    }
                }
                _ => {}
            }
        }
        panic!("`{signature}` body never closes");
    }

    #[test]
    fn every_forward_variant_reads_its_hooked_material_before_shading() {
        for atmosphere in [false, true] {
            for air_shadow in [false, true] {
                let source = compose(atmosphere, air_shadow, false);
                let variant = format!("atmosphere {atmosphere}, air shadow {air_shadow}");
                let point = material_hook_point(&source)
                    .unwrap_or_else(|error| panic!("{variant}: {error}"));
                let read = function_body(&source, "fn read_surface_material(");
                assert!(
                    read.start <= point.start && point.end <= read.end,
                    "{variant}: the hook point is not in the shared material reader"
                );
                let shade = function_body(&source, "fn shade(input: VertexOutput,");
                assert!(
                    source[shade].contains("read_surface_material(input)"),
                    "{variant}: shading no longer uses the shared material reader"
                );
                let record = struct_body(&source, "MaterialRecord");
                for field in [
                    "base: vec4<f32>",
                    "emissive_cutoff: vec4<f32>",
                    "surface: vec4<f32>",
                ] {
                    assert!(
                        record.contains(field),
                        "{variant}: MaterialRecord lost {field}"
                    );
                }
                let output = struct_body(&source, "VertexOutput");
                for field in [
                    "uv: vec2<f32>",
                    "normal: vec3<f32>",
                    "world_position: vec3<f32>",
                ] {
                    assert!(
                        output.contains(field),
                        "{variant}: VertexOutput lost {field}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_missing_or_repeated_hook_point_is_refused_by_name() {
        let read = "materials[input.material]";
        assert_eq!(
            material_hook_point(&format!("a {read} b")),
            Ok(2..2 + read.len())
        );
        assert_eq!(material_hook_point("a b"), Err(HookPointError::Missing));
        assert_eq!(
            material_hook_point(&format!("{read}{read}{read}")),
            Err(HookPointError::Duplicate(3))
        );
        assert_eq!(
            HookPointError::Missing.to_string(),
            "the scene shader has no `scene material read` hook point"
        );
        assert_eq!(
            HookPointError::Duplicate(2).to_string(),
            "the scene shader has 2 `scene material read` hook points where exactly one is required"
        );
    }
}

#[cfg(test)]
mod ambient_occlusion_selection {
    use super::*;
    use crate::capabilities::{
        AmbientOcclusionRequest, AmbientOcclusionSelection, RayStructureSelection,
    };
    use crate::shaders::{AtmosphereVariant, CloudVariant, SceneVariant};

    #[test]
    fn forward_source_shares_indirect_occlusion_and_off_preserves_bytes() {
        for atmosphere in [AtmosphereVariant::Absent, AtmosphereVariant::Clear] {
            let variant = SceneVariant {
                lighting: Lighting::Clear,
                atmosphere,
                cloud: CloudVariant::Absent,
                charts: overlay::ChartBindings::Uniform,
                wetness: None,
                sun_path: None,
                shadows: SunShadows::Disabled,
                mapped_sun: MappedSunFilter::WideGather,
                sun: SunShadowMethod::Maps,
                lamps: None,
                soft_sun: false,
                occlusion: None,
                bounce: false,
                probes: false,
                translucent: false,
                reflections: false,
                laid: false,
                rain: false,
            };
            let source = |request| {
                let selection =
                    AmbientOcclusionSelection::resolve(request, RayStructureSelection::Enabled)
                        .unwrap();
                main_source(SceneVariant {
                    occlusion: selection.method,
                    ..variant
                })
            };
            assert_eq!(source(AmbientOcclusionRequest::Off), main_source(variant));
            let radius = |preferred| {
                source(AmbientOcclusionRequest::Radius {
                    metres: 1.0,
                    preferred,
                })
            };
            let screen = radius(AmbientOcclusionMethod::ScreenSpace);
            let traced = radius(AmbientOcclusionMethod::Traced);
            for source in [&screen, &traced] {
                // Both terms of the occlusion loss come from the same
                // environment evaluation, even with a mirrored sky.
                let body = source
                    .split_once("fn opaque_radiance(")
                    .unwrap()
                    .1
                    .split_once("\n}")
                    .unwrap()
                    .0;
                assert!(!body.contains("indirect_radiance("));
                assert_eq!(body.matches("ambient_indirect(").count(), 1);
                for name in [
                    "ambient_contact",
                    "ambient_indirect",
                    "ambient_previous_pixel",
                ] {
                    assert_eq!(source.matches(&format!("fn {name}(")).count(), 1);
                    assert_eq!(source.matches(&format!("{name}(")).count(), 2);
                }
            }
            // The methods share one forward source, and traced appends its receiver.
            assert_eq!(
                traced,
                screen + wgsl!("synthetic/raytrace/ambient_receiver.wgsl")
            );
        }
    }

    #[test]
    fn probe_volume_scales_environment_reflection_in_every_variant() {
        for (label, lighting) in [
            ("clear", Lighting::Clear),
            ("overlay", Lighting::Overlay),
            ("overlay_and_haze", Lighting::OverlayAndHaze),
        ] {
            for (occlusion, reflections, laid) in [
                (None, false, false),
                (Some(AmbientOcclusionMethod::ScreenSpace), false, false),
                (Some(AmbientOcclusionMethod::ScreenSpace), true, false),
                (Some(AmbientOcclusionMethod::ScreenSpace), true, true),
                (Some(AmbientOcclusionMethod::Traced), false, false),
            ] {
                let source = main_source(SceneVariant {
                    lighting,
                    atmosphere: AtmosphereVariant::Clear,
                    cloud: CloudVariant::Absent,
                    charts: overlay::ChartBindings::Uniform,
                    wetness: None,
                    sun_path: None,
                    shadows: SunShadows::Enabled,
                    mapped_sun: MappedSunFilter::WideGather,
                    sun: SunShadowMethod::Maps,
                    lamps: None,
                    soft_sun: false,
                    occlusion,
                    bounce: occlusion.is_some(),
                    probes: true,
                    translucent: false,
                    reflections,
                    laid,
                    rain: false,
                });
                // With occlusion, the light contact leaves is dimmed as the whole of it is. A surface
                // that asks what the frame shows there asks the sky once.
                let expected_sites = match (occlusion, reflections) {
                    (None, _) => 1,
                    (Some(_), true) => 2,
                    (Some(_), false) => 3,
                };
                assert_eq!(
                    source.matches("environment_open_sky*environment").count(),
                    expected_sites,
                    "lighting={label} occlusion={occlusion:?} must scale every environment reflection site"
                );
                assert_eq!(
                    source.matches("diffuse+ao*environment*ess").count(),
                    0,
                    "unscaled environment reflection remained in lighting={label} occlusion={occlusion:?}"
                );
                let module = wgpu::naga::front::wgsl::parse_str(&source)
                    .unwrap_or_else(|err| panic!("parse failed: {}", err.emit_to_string(&source)));
                assert!(
                    crate::shaders::counted_loops::all_end(&module),
                    "a loop of the light step has to be counted: occlusion={occlusion:?} laid={laid}"
                );
                assert_eq!(
                    crate::shaders::counted_loops::keep_counts(&module),
                    cfg!(target_os = "macos")
                );
                wgpu::naga::valid::Validator::new(
                    wgpu::naga::valid::ValidationFlags::all(),
                    wgpu::naga::valid::Capabilities::all(),
                )
                .validate(&module)
                .unwrap_or_else(|err| {
                    panic!(
                        "validation failed for lighting={label} occlusion={occlusion:?}: {err:?}"
                    )
                });
            }
        }
    }

    #[test]
    fn unprobed_weather_ambient_scales_every_environment_site_and_validates() {
        for (label, lighting) in [
            ("clear", Lighting::Clear),
            ("overlay", Lighting::Overlay),
            ("overlay_and_haze", Lighting::OverlayAndHaze),
        ] {
            for (occlusion, reflections, translucent) in [
                (None, false, false),
                (None, false, true),
                (Some(AmbientOcclusionMethod::ScreenSpace), false, false),
                (Some(AmbientOcclusionMethod::ScreenSpace), true, false),
                (Some(AmbientOcclusionMethod::ScreenSpace), true, true),
            ] {
                let source = main_source(SceneVariant {
                    lighting,
                    atmosphere: AtmosphereVariant::Clear,
                    cloud: CloudVariant::Absent,
                    charts: overlay::ChartBindings::Uniform,
                    wetness: None,
                    sun_path: None,
                    shadows: SunShadows::Enabled,
                    mapped_sun: MappedSunFilter::WideGather,
                    sun: SunShadowMethod::Maps,
                    lamps: None,
                    soft_sun: false,
                    occlusion,
                    bounce: false,
                    probes: false,
                    translucent,
                    reflections,
                    laid: false,
                    rain: true,
                });
                let expected_sites = match (occlusion, reflections) {
                    (None, _) => 1,
                    (Some(_), true) => 2,
                    (Some(_), false) => 3,
                };
                assert_eq!(
                    source.matches("environment_open_sky*environment").count(),
                    expected_sites,
                    "lighting={label} occlusion={occlusion:?} must scale every environment reflection site"
                );
                assert!(source.contains("fn weather_ambient_scale("));
                let module = wgpu::naga::front::wgsl::parse_str(&source)
                    .unwrap_or_else(|err| panic!("parse failed: {}", err.emit_to_string(&source)));
                wgpu::naga::valid::Validator::new(
                    wgpu::naga::valid::ValidationFlags::all(),
                    wgpu::naga::valid::Capabilities::all(),
                )
                .validate(&module)
                .unwrap_or_else(|err| {
                    panic!(
                        "validation failed for lighting={label} occlusion={occlusion:?}: {err:?}"
                    )
                });
                let late_src = late(&source, true, false);
                assert!(late_src.contains("sky * weather_ambient_scale(normal)"));
                let late_module =
                    wgpu::naga::front::wgsl::parse_str(&late_src).unwrap_or_else(|err| {
                        panic!("late parse failed: {}", err.emit_to_string(&late_src))
                    });
                wgpu::naga::valid::Validator::new(
                    wgpu::naga::valid::ValidationFlags::all(),
                    wgpu::naga::valid::Capabilities::all(),
                )
                .validate(&late_module)
                .unwrap_or_else(|err| panic!("late validation failed for {label}: {err:?}"));
            }
        }
    }

    #[test]
    fn rained_light_composes_cloud_gate_and_traced_or_fallback_flash_helpers() {
        for (cloud_label, cloud) in [
            ("absent", CloudVariant::Absent),
            ("gpu", CloudVariant::Gpu),
            ("gpu_ground", CloudVariant::GpuGround),
        ] {
            for (shadows, sun, lamps, soft_sun) in [
                (SunShadows::Disabled, SunShadowMethod::Maps, None, false),
                (SunShadows::Enabled, SunShadowMethod::Maps, None, false),
                (
                    SunShadows::Enabled,
                    SunShadowMethod::Maps,
                    Some(LampShadowMethod::Traced),
                    false,
                ),
                (SunShadows::Enabled, SunShadowMethod::Traced, None, false),
                (SunShadows::Enabled, SunShadowMethod::Traced, None, true),
            ] {
                for (probes, translucent, laid) in [
                    (false, false, false),
                    (true, true, false),
                    (true, false, true),
                ] {
                    let has_cloud = cloud.present();
                    let has_traced = (shadows == SunShadows::Enabled
                        && sun == SunShadowMethod::Traced)
                        || lamps == Some(LampShadowMethod::Traced);
                    let source = main_source(SceneVariant {
                        lighting: Lighting::OverlayAndHaze,
                        atmosphere: AtmosphereVariant::Shadowed,
                        cloud,
                        charts: overlay::ChartBindings::Uniform,
                        wetness: None,
                        sun_path: None,
                        shadows,
                        mapped_sun: MappedSunFilter::WideGather,
                        sun,
                        lamps,
                        soft_sun,
                        occlusion: Some(AmbientOcclusionMethod::ScreenSpace),
                        bounce: probes,
                        probes,
                        translucent,
                        reflections: false,
                        laid,
                        rain: true,
                    });
                    if has_cloud {
                        assert!(
                            source.contains(
                                "fn weather_local_cloud(at: vec3<f32>) -> f32 { return cloud_factor(at); }"
                            ),
                            "cloud={cloud_label} must gate weather snow on cloud_factor(at)"
                        );
                    } else {
                        assert!(
                            source.contains(
                                "fn weather_local_cloud(at: vec3<f32>) -> f32 { return 1.0; }"
                            ),
                            "no-cloud variant must stub weather_local_cloud to 1.0"
                        );
                    }
                    if has_traced {
                        assert!(
                            source.contains("shadow_ray_blocked(origin, tap_dir, max_d)"),
                            "traced rain variant must trace direct lightning shadows"
                        );
                        assert!(
                            source.contains("closest_shadow_hit(origin, dir, 24.0)"),
                            "traced rain variant must trace sky/window bounce fill"
                        );
                    } else {
                        assert!(
                            source.contains(
                                "return mix(0.08, 1.0, rain_reach_ex(at, facing, false).open);"
                            ),
                            "non-traced rain variant must keep portable rain_reach_ex fallback"
                        );
                    }
                    let module =
                        wgpu::naga::front::wgsl::parse_str(&source).unwrap_or_else(|err| {
                            panic!("parse failed: {}", err.emit_to_string(&source))
                        });
                    if !soft_sun {
                        assert!(
                            crate::shaders::counted_loops::all_end(&module),
                            "weather lighting loops must remain counted: cloud={cloud_label} sun={sun:?}"
                        );
                    }
                    wgpu::naga::valid::Validator::new(
                        wgpu::naga::valid::ValidationFlags::all(),
                        wgpu::naga::valid::Capabilities::all(),
                    )
                    .validate(&module)
                    .unwrap_or_else(|err| {
                        panic!("validation failed for cloud={cloud_label} sun={sun:?}: {err:?}")
                    });
                    if !laid {
                        let late_src = late(&source, shadows == SunShadows::Enabled, has_cloud);
                        let late_module = wgpu::naga::front::wgsl::parse_str(&late_src)
                            .unwrap_or_else(|err| {
                                panic!("late parse failed: {}", err.emit_to_string(&late_src))
                            });
                        wgpu::naga::valid::Validator::new(
                            wgpu::naga::valid::ValidationFlags::all(),
                            wgpu::naga::valid::Capabilities::all(),
                        )
                        .validate(&late_module)
                        .unwrap_or_else(|err| {
                            panic!(
                                "late validation failed for cloud={cloud_label} sun={sun:?}: {err:?}"
                            )
                        });
                    }
                }
            }
        }
    }
}
