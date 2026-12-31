// Blades of grass in the scene's own light.
struct GrassRow {
    @location(0) root: vec3<f32>,
    @location(1) size: vec2<f32>,
    @location(2) faces: vec2<f32>,
    @location(3) leans: vec2<f32>,
    @location(4) leant: vec2<f32>,
    @location(5) colour: vec4<f32>,
    @location(6) ground: vec4<f32>,
    @location(7) parts: u32,
}
struct GrassOutput {
    @builtin(position) position: vec4<f32>,
    // Across it from -1 to 1 or 2 for a petal, along it from 0 to 1, and how much of the light there
    // is a meadow's.
    @location(0) place: vec3<f32>,
    // Linear RGB blade colour and shelter exposure (0 under a roof, 1 open sky) packed in one flat vec4.
    @location(1) @interpolate(flat) colour_open: vec4<f32>,
    @location(2) normal: vec3<f32>,
    @location(3) world_position: vec3<f32>,
    @location(4) clip_delta: vec4<f32>,
    @location(5) @interpolate(flat) history_valid: u32,
    @location(6) current_clip: vec4<f32>,
    // The ground's normal, and how dry it is.
    @location(7) @interpolate(flat) ground: vec4<f32>,
}

struct GrassCurve { at: vec3<f32>, along: vec3<f32> }

// A blade is an arc of its own length, however far its tip leans.
fn grass_curve(lean: vec2<f32>, long: f32, along: f32) -> GrassCurve {
    let turn = max(length(lean), 1e-3);
    let way = lean / turn;
    let here = turn * along;
    let out = long * (1.0 - cos(here)) / turn;
    let up = long * sin(here) / turn;
    return GrassCurve(vec3(way.x * out, up, way.y * out), vec3(way.x * sin(here), cos(here), way.y * sin(here)));
}

fn grass_out(row: GrassRow, world: vec4<f32>, was: vec3<f32>, slope: vec3<f32>, weather_open: f32) -> GrassOutput {
    var output: GrassOutput;
    output.position = view.view_proj * world;
    output.current_clip = view.unjittered_view_proj * world;
    output.world_position = world.xyz;
    output.ground = vec4(slope, row.ground.z);
    output.colour_open = vec4(row.colour.rgb * row.colour.rgb, weather_open);
    output.history_valid = ground.history & (row.parts >> 8u);
    output.clip_delta = select(vec4(0.0), (view.previous_view_proj - view.unjittered_view_proj) * world
        + view.previous_view_proj * vec4(was, 0.0), output.history_valid != 0u);
    return output;
}

// Deterministic per-blade hash in [-1, 1]^4 from its constant root XZ (zero temporal swim).
fn grass_blade_hash(root_xz: vec2<f32>) -> vec4<f32> {
    let q = vec2<u32>(vec2<i32>(round(root_xz * 2048.0)));
    var h = vec4(
        q.x * 1664525u + q.y * 1013904223u + 0x9E3779B1u,
        ((q.y * 2246822519u) ^ (q.x * 3266489917u)) + 0x85EBCA77u,
        (q.x ^ (q.y * 668265263u)) * 374761393u + 0xC2B2AE3Du,
        (q.y ^ (q.x * 2654435761u)) * 668265263u + 0x165667B1u,
    );
    h = (h ^ (h >> vec4(16u))) * 0x45D9F3Bu;
    h = (h ^ (h >> vec4(16u))) * 0x45D9F3Bu;
    h = h ^ (h >> vec4(16u));
    return vec4<f32>(h & vec4(65535u)) * (2.0 / 65535.0) - 1.0;
}

// Subtle per-blade root XZ micro-jitter (+/-0.11 m) along the local terrain tangent plane to break
// up parallel wind-bent furrow rows without floating, sinking, or temporal swim.
fn grass_jittered_root(row: GrassRow, jitter: vec2<f32>) -> vec3<f32> {
    let shift = jitter * 0.11;
    let up = sqrt(max(1.0 - dot(row.ground.xy, row.ground.xy), 0.0));
    let dy = clamp(-dot(row.ground.xy, shift) / max(up, 0.35), -0.08, 0.08);
    return row.root + vec3(shift.x, dy, shift.y);
}

fn grass_snow_lean(lean: vec2<f32>, faces: vec2<f32>, snow_load: f32, cs: vec2<f32>, scale: f32) -> vec2<f32> {
    let varied = vec2(lean.x * cs.x - lean.y * cs.y, lean.x * cs.y + lean.y * cs.x) * scale;
    if snow_load <= 0.0 {
        let len2 = dot(varied, varied);
        return select(varied, varied * (2.15 * inverseSqrt(len2)), len2 > 4.6225);
    }
    let bury = smoothstep(0.28, 0.90, snow_load);
    let bent = varied + faces * (0.65 * snow_load + 0.45 * bury);
    let len2 = dot(bent, bent);
    return select(bent, bent * (2.15 * inverseSqrt(len2)), len2 > 4.6225);
}

@vertex fn grass_vertex(@builtin(vertex_index) index: u32, row: GrassRow) -> GrassOutput {
    let parts = row.parts & 255u;
    let along = f32(index >> 1u) / f32(parts);
    let side = select(f32(index & 1u) * 2.0 - 1.0, 0.0, index == 2u * parts);
    let jitter = grass_blade_hash(row.root.xz);
    let root = grass_jittered_root(row, jitter.xy);
    let ground_up = sqrt(max(1.0 - dot(row.ground.xy, row.ground.xy), 0.0));
    let slope = vec3(row.ground.x, ground_up, row.ground.y);
    let weather_open = grass_weather_open(root);
    let snow_load = grass_snow_weight(weather_open);
    let gw_v = grass_weather_factors(root, vec3(0.0, 1.0, 0.0), weather_open);
    var local_snow = 0.0;
    var cold_frost = 0.0;
    var macro_drift = 0.5;
    if gw_v.snow > 0.01 || gw_v.ice > 0.12 {
        macro_drift = grass_winter_macro(root.xz);
        local_snow = grass_local_snow(gw_v.snow, macro_drift, gw_v.melt);
        cold_frost = smoothstep(0.12, 0.70, gw_v.ice) * (1.0 - smoothstep(0.04, 0.42, gw_v.melt));
    }
    var bury_fade = 1.0;
    if local_snow > 0.68 {
        let slope_hold = smoothstep(0.44, 0.72, ground_up);
        bury_fade = 1.0 - smoothstep(0.68, 0.94, local_snow * slope_hold * (1.0 - smoothstep(0.04, 0.25, gw_v.melt)));
        if bury_fade <= 0.04 {
            var culled: GrassOutput;
            culled.position = vec4(0.0, 0.0, 2.0, 1.0);
            return culled;
        }
    }
    let bend_load = max(snow_load, local_snow * 0.65);
    let dist_tuck = smoothstep(0.06, 0.40, row.colour.a)
        * clamp(max(cold_frost * 0.65, local_snow), 0.0, 1.0);
    let blade_len = row.size.x
        * (1.0 - 0.18 * cold_frost * (1.0 - local_snow))
        * mix(1.0, 0.22, local_snow)
        * mix(1.0, 0.40, dist_tuck)
        * bury_fade;
    let turn = jitter.z * 0.10;
    let cs = vec2(cos(turn), sin(turn));
    let scale = 1.0 + jitter.w * 0.10;
    let leans = grass_snow_lean(row.leans, row.faces, bend_load, cs, scale);
    let curve = grass_curve(leans, blade_len, along);
    let middle = root + curve.at;
    let v = normalize(view.camera_xyz_time.xyz - middle);
    // Its width lies across the way it faces. One seen edge on turns toward the eye a little, or
    // it would be gone.
    var across = vec3(-row.faces.y, 0.0, row.faces.x);
    let seen = normalize(cross(curve.along, v) + vec3(1e-6, 0.0, 0.0));
    let shows = dot(across, seen);
    across = normalize(across + seen * select(-1.0, 1.0, shows >= 0.0) * (1.0 - abs(shows)) * 1.2);
    // Broad below and pointed above. One of a single stretch is a triangle of the same area.
    let tapers = select(sqrt(1.0 - along) * (0.72 + 0.28 * min(along * 4.0, 1.0)), 1.36, parts == 1u);
    // No part of it is much thinner than a pixel, or it would break into dots. A picture drawn smaller
    // than it is shown has fewer pixels to put together again, so there it is as much broader.
    let fewer = clamp(exp2(-1.0 - view.mip_bias), 1.0, 1.6);
    let least = fewer * ground.grass_pixel * distance(view.camera_xyz_time.xyz, middle);
    let half = 0.5 * max(max(row.size.y, least) * tapers, 0.7 * least * step(along, 0.99)) * side
        * smoothstep(0.0, 0.20, bury_fade);
    let world = vec4(middle + across * half, 1.0);
    var was = vec3(0.0);
    if (ground.history & (row.parts >> 8u)) != 0u && any(row.leant != row.leans) {
        let leant = grass_snow_lean(row.leant, row.faces, bend_load, cs, scale);
        was = grass_curve(leant, blade_len, along).at - curve.at;
    }
    var output = grass_out(row, world, was, slope, weather_open);
    // Round across, so that it is not lit as one flat strip.
    output.normal = cross(across, curve.along) + across * side * 0.45;
    output.place = vec3(side, along, row.colour.a);
    return output;
}

// The flower on the tip of a blade: six petals in a shallow cup, or one square seen from far off.
@vertex fn grass_flower_vertex(@builtin(vertex_index) index: u32, row: GrassRow) -> GrassOutput {
    let jitter = grass_blade_hash(row.root.xz);
    let root = grass_jittered_root(row, jitter.xy);
    let ground_up = sqrt(max(1.0 - dot(row.ground.xy, row.ground.xy), 0.0));
    let slope = vec3(row.ground.x, ground_up, row.ground.y);
    let weather_open = grass_weather_open(root);
    let snow_load = grass_snow_weight(weather_open);
    let gw_v = grass_weather_factors(root, vec3(0.0, 1.0, 0.0), weather_open);
    var local_snow = 0.0;
    var cold_frost = 0.0;
    var macro_drift = 0.5;
    if gw_v.snow > 0.01 || gw_v.ice > 0.12 {
        macro_drift = grass_winter_macro(root.xz);
        local_snow = grass_local_snow(gw_v.snow, macro_drift, gw_v.melt);
        cold_frost = smoothstep(0.12, 0.70, gw_v.ice) * (1.0 - smoothstep(0.04, 0.42, gw_v.melt));
    }
    let flower_hide = max(local_snow, cold_frost * 0.85);
    if flower_hide >= 0.85 {
        var culled: GrassOutput;
        culled.position = vec4(0.0, 0.0, 2.0, 1.0);
        return culled;
    }
    var bury_fade = 1.0;
    if local_snow > 0.68 {
        let slope_hold = smoothstep(0.44, 0.72, ground_up);
        bury_fade = 1.0 - smoothstep(0.68, 0.94, local_snow * slope_hold * (1.0 - smoothstep(0.04, 0.25, gw_v.melt)));
    }
    let bend_load = max(snow_load, local_snow * 0.65);
    let dist_tuck = smoothstep(0.06, 0.40, row.colour.a)
        * clamp(max(cold_frost * 0.65, local_snow), 0.0, 1.0);
    let blade_len = row.size.x
        * (1.0 - 0.18 * cold_frost * (1.0 - local_snow))
        * mix(1.0, 0.22, local_snow)
        * mix(1.0, 0.40, dist_tuck)
        * bury_fade;
    let turn_j = jitter.z * 0.10;
    let cs = vec2(cos(turn_j), sin(turn_j));
    let scale = 1.0 + jitter.w * 0.10;
    let leans = grass_snow_lean(row.leans, row.faces, bend_load, cs, scale);
    let curve = grass_curve(leans, blade_len, 1.0);
    let middle = root + curve.at;
    let v = normalize(view.camera_xyz_time.xyz - middle);
    let small = (row.parts & 255u) == 1u;
    let petal = index / 6u;
    let corner = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u)[index % 6u];
    let up = normalize(mix(normalize(curve.along + vec3(0.0, 0.6, 0.0)), v, select(0.25, 0.4, small)));
    let east = normalize(cross(up, vec3(row.faces.y, 0.0, -row.faces.x)) + vec3(1e-5, 0.0, 0.0));
    let south = cross(east, up);
    let turn = GRASS_TURN * f32(petal) / 6.0;
    var out = vec2(0.0);
    var lift = 0.0;
    if small {
        let place = vec2(f32((corner + 1u) & 2u), f32(corner & 2u)) - 1.0;
        // As much of it as there is of six petals.
        out = place * 0.62;
    } else {
        let far = array<f32, 4>(0.12, 0.72, 1.0, 0.72)[corner];
        let aside = array<f32, 4>(0.0, -0.42, 0.0, 0.42)[corner];
        out = vec2(cos(turn + aside), sin(turn + aside)) * far;
        lift = 0.34 * far * far;
    }
    let flower_vis = 1.0 - smoothstep(0.0, 0.85, flower_hide);
    let petal_scale = row.size.y * (1.0 - 0.75 * snow_load) * flower_vis;
    let world = vec4(middle + (east * out.x + south * out.y + up * lift) * petal_scale, 1.0);
    var was = vec3(0.0);
    if (ground.history & (row.parts >> 8u)) != 0u && any(row.leant != row.leans) {
        let leant = grass_snow_lean(row.leant, row.faces, bend_load, cs, scale);
        was = grass_curve(leant, blade_len, 1.0).at - curve.at;
    }
    var output = grass_out(row, world, was, slope, weather_open);
    output.normal = up - (east * out.x + south * out.y) * 0.6;
    output.place = vec3(2.0, 0.85, row.colour.a);
    return output;
}

// The scene's light on a blade. Blades are a pixel or two wide, so most pixels of them are worked
// out for two or three at once. What only shows on a broad surface is left out: reflections found on
// the screen, contact and the light of what lies beside it. The sky's gloss is a fit to the scene's
// own, with the light that arrives there for its colour.
fn grass_radiance(input: GrassOutput, colour: vec3<f32>, rough: f32, normal: vec3<f32>,
    v: vec3<f32>, open: f32, lit: vec3<f32>) -> vec4<f32> {
    let faces = max(dot(normal, v), 0.0);
    let fit = rough * vec4(-1.0, -0.0275, -0.572, 0.022) + vec4(1.0, 0.0425, 1.04, -0.04);
    let bent = min(fit.x * fit.x, exp2(-9.28 * faces)) * fit.x + fit.y;
    let gloss = 0.04 * (fit.z - 1.04 * bent) + fit.w + 1.04 * bent;
    let sky = ambient_irradiance(normal, input.world_position, input.position) * open / 3.14159265;
    let all = lit + mix(colour, vec3(1.0), gloss) * sky
        + grass_lamps(colour, rough, normal, v, input.world_position, input.position, input.ground.xyz);
    let seen = aerial_colour(select(vec3(0.0), all, all >= vec3(0.0)), input.world_position, input.position);
    return vec4(clamp(seen * scene_storage_scale(), vec3(0.0), vec3(MAX_FINITE_HALF)), 1.0);
}

// One that leans to a Sun ahead may turn from the eye, and nothing would light it. It is brought just
// round, as the scene does with every surface.
fn grass_faced(normal: vec3<f32>, v: vec3<f32>) -> vec3<f32> {
    return normalize(normal + v * max(0.02 - dot(normal, v), 0.0));
}

fn grass_shade(input: GrassOutput, shadowed: bool) -> FragmentOutput {
    var plain: VertexOutput;
    plain.position = input.position;
    plain.normal = input.ground.xyz;
    plain.world_position = input.world_position;
    plain.clip_delta = input.clip_delta;
    plain.history_valid = input.history_valid;
    plain.current_clip = input.current_clip;
    let v = normalize(view.camera_xyz_time.xyz - input.world_position);
    let sun = light.direction_to_light.xyz;
    let far = input.place.z;
    let along = input.place.y;
    let slope = input.ground.xyz;
    var n = normalize(input.normal);
    if dot(n, v) < 0.0 { n = -n; }
    // Blades stand in one another's shade, deeper where the Sun is low, and hide the sky below.
    let deep = 1.0 - along;
    let slope_sun = dot(slope, sun);
    let high = max(slope_sun, 0.0);
    let reached = exp(-0.9 * deep * deep / (0.25 + high)) * smoothstep(-0.06, 0.03, slope_sun);
    let open = mix(0.42, 1.0, along * (2.0 - along));
    let base_colour = input.colour_open.rgb;
    let weather_open = input.colour_open.a;
    let gw = grass_weather_factors(input.world_position, slope, weather_open);
    let has_weather = (gw.wet + gw.snow + gw.ice + gw.dust + gw.flash + gw.melt) > 0.0;
    let frost_thaw = 1.0 - smoothstep(0.04, 0.42, gw.melt);
    let melt_active = smoothstep(0.04, 0.34, gw.melt);
    var arrives = vec3(0.0);
    var sun_seen = 0.0;
    let closed_deck = environment_light.sky_diffuse[2].w != 0.0
        && environment_light.sky_diffuse[4].w >= 0.97;
    if !closed_deck && (slope_sun > -0.06 || gw.snow > 0.12 || gw.ice > 0.12) {
        let cloud = grass_clouds(input.world_position);
        if cloud > 0.002 {
            var seen = 1.0;
            if shadowed { seen = grass_sun(input.world_position, slope); }
            sun_seen = seen;
            if seen > 0.0 {
                arrives = sun_irradiance(input.world_position) * (cloud * seen);
            }
        }
    }
    var rough = mix(0.42, 0.62, input.ground.w);
    // A blade is lighter towards its tip. A petal is one colour, and gives back less than falls on it.
    let bright = select(0.80 + 0.55 * along, 0.72, input.place.x > 1.5);
    var colour = base_colour * bright;
    var canopy_col = base_colour;
    var canopy_normal = slope;
    var canopy_occ = 1.0;
    var cold_frost = 0.0;
    var local_snow = 0.0;
    var macro_drift = 0.5;
    if has_weather && (gw.ice > 0.12 || gw.snow > 0.01) {
        macro_drift = grass_winter_macro(input.world_position.xz);
        cold_frost = smoothstep(0.12, 0.70, gw.ice) * frost_thaw;
        local_snow = grass_local_snow(gw.snow, macro_drift, gw.melt);
    }
    let winter_amt = clamp(max(cold_frost, local_snow), 0.0, 1.0);
    if far > 0.001 {
        let canopy_fade = smoothstep(0.0, 0.10, slope_sun)
            * (1.0 - clamp(max(local_snow, cold_frost * 0.80), 0.0, 1.0));
        if canopy_fade > 0.001 {
            let canopy = grass_canopy(base_colour, slope, v, sun);
            canopy_col = mix(base_colour, canopy.colour, canopy_fade);
            canopy_normal = normalize(mix(slope, canopy.normal, canopy_fade));
            canopy_occ = mix(1.0, canopy.occlusion, canopy_fade);
        }
    }
    var winter_cover = 0.0;
    if has_weather {
        // Rain wets blades darker while keeping damp-matte roughness (0.48..0.58) so storm
        // lightning and night streetlamps never turn wet grass into blinding white chrome.
        // Below freezing, surface moisture freezes into frost rather than dark liquid green.
        let liquid_wet = gw.wet * (1.0 - smoothstep(0.12, 0.55, gw.ice) * frost_thaw);
        if liquid_wet > 0.01 {
            colour *= mix(1.0, 0.68, liquid_wet);
            canopy_col *= mix(1.0, 0.72, liquid_wet);
            let wet_rough = mix(0.48, 0.58, input.ground.w);
            rough = max(mix(rough, wet_rough, liquid_wet * 0.75), 0.48);
        }
        // Blowing sand and dust storms warm and ochre-mute exposed dry grass blades.
        if gw.dust > 0.25 {
            let dust_coat = smoothstep(0.25, 0.90, gw.dust)
                * (1.0 - gw.wet * 0.70)
                * (1.0 - smoothstep(0.05, 0.25, gw.snow));
            if dust_coat > 0.01 {
                let dry_ochre = vec3(0.46, 0.34, 0.20);
                colour = mix(colour, dry_ochre, dust_coat * (0.28 + 0.26 * along));
                canopy_col = mix(canopy_col, dry_ochre, dust_coat * 0.40);
                rough = mix(rough, max(rough, 0.78), dust_coat * 0.55);
            }
        }
        // Cohesive cold-frost desaturation: whenever freezing temperatures set in (`gw.ice > 0.12`),
        // desaturate green/yellow blades smoothly into muted wintry cold-sage and gently silver-frost
        // upper blade halves along low-frequency macro clusters (never per-blade white/green toggling).
        if cold_frost > 0.005 {
            let sun_lit = sun_seen * smoothstep(-0.02, 0.18, high);
            let winter_sage = vec3(0.16, 0.20, 0.19);
            colour = mix(colour, winter_sage, cold_frost * 0.65);
            canopy_col = mix(canopy_col, winter_sage, cold_frost * 0.65);
            let frost_col = mix(vec3(0.24, 0.29, 0.34), vec3(0.36, 0.42, 0.48), sun_lit);
            let frost_cluster = mix(0.32, 0.88, macro_drift);
            let dist_sun_frost = smoothstep(0.06, 0.32, far) * sun_lit;
            let along_frost = mix(smoothstep(0.20, 0.92, along), 0.62 + 0.38 * along, dist_sun_frost);
            let frost_open = mix(0.20, 1.0, weather_open);
            let frost_upper = cold_frost * along_frost * frost_cluster
                * mix(0.34, 0.86, sun_lit) * frost_open;
            colour = mix(colour, frost_col, frost_upper);
            canopy_col = mix(canopy_col, frost_col, cold_frost * frost_cluster * mix(0.26, 0.62, sun_lit) * frost_open);
        }
        // Macro-coherent snow-drift burial: where smooth world-space drifts cover the ground,
        // blend tucked blades cleanly into calibrated snowpack albedo matching `rain.wgsl` so
        // snow pillows read seamlessly with zero 1-pixel salt-and-pepper stipple. During active
        // warm thaw, shift lingering drift remnants into dark damp-matte wet slush.
        if local_snow > 0.005 {
            let snow_base = vec3(0.38, 0.44, 0.52);
            let snow_tip = vec3(0.45, 0.50, 0.58);
            let fresh_snow = mix(snow_base, snow_tip, smoothstep(0.05, 0.85, along));
            let slush_col = vec3(0.24, 0.28, 0.31);
            let snow_albedo = mix(fresh_snow, slush_col, melt_active);
            let snow_blend = clamp(local_snow * mix(0.88, 1.0, smoothstep(0.05, 0.68, along))
                * mix(1.0, 0.75, melt_active), 0.0, 0.98);
            colour = mix(colour, snow_albedo, snow_blend);
            let canopy_snow = mix(mix(snow_base, snow_tip, 0.55), slush_col, melt_active);
            canopy_col = mix(canopy_col, canopy_snow, clamp(local_snow * mix(0.97, 0.75, melt_active), 0.0, 0.98));
        }
        // Raise roughness cleanly on frosted/snow-dusted blades so distant sub-pixel frosted
        // slopes stay temporally calm with zero specular twinkle as the camera moves.
        if winter_amt > 0.001 {
            let winter_rough = mix(mix(0.68, 0.84, winter_amt), mix(0.58, 0.72, winter_amt), melt_active);
            rough = mix(rough, max(rough, winter_rough), smoothstep(0.0, 0.25, winter_amt));
        }
        winter_cover = clamp(max(local_snow, cold_frost * 0.75), 0.0, 1.0);
    }
    rough = max(rough, 0.36);
    var blade_normal = normalize(n + slope * 0.25);
    let normal_calm = clamp(max(local_snow * 0.94, cold_frost * mix(0.42, 0.84, far)), 0.0, 0.96);
    if normal_calm > 0.0 {
        blade_normal = normalize(mix(blade_normal, slope, normal_calm));
    }
    let canopy_rough = mix(0.92, 0.82, winter_cover);
    let shade_far = clamp(far + winter_amt * smoothstep(0.05, 0.32, far) * 0.45, 0.0, 1.0);
    let final_colour = select(colour, mix(colour, canopy_col, shade_far), shade_far > 0.001);
    let final_rough = select(rough, mix(rough, canopy_rough, shade_far), shade_far > 0.001);
    let low_far = ground.grass_wider > 2.0 && far > 0.25;
    let canopy_normal_calm = clamp(max(local_snow * 0.96, cold_frost * 0.84), 0.0, 0.96);
    var normal: vec3<f32>;
    var level: vec3<f32>;
    var final_normal: vec3<f32>;
    if low_far {
        var canopy_n = canopy_normal;
        if canopy_normal_calm > 0.0 {
            canopy_n = normalize(mix(canopy_n, slope, canopy_normal_calm));
        }
        final_normal = grass_faced(normalize(mix(blade_normal, canopy_n, shade_far)), v);
        normal = final_normal;
        level = final_normal;
    } else {
        normal = grass_faced(blade_normal, v);
        level = normal;
        if shade_far > 0.001 {
            var canopy_n = canopy_normal;
            if canopy_normal_calm > 0.0 {
                canopy_n = normalize(mix(canopy_n, slope, canopy_normal_calm));
            }
            level = grass_faced(canopy_n, v);
        }
        final_normal = select(normal, normalize(mix(normal, level, shade_far)), shade_far > 0.001);
    }
    var lit = vec3(0.0);
    let reach_lift = clamp(max(local_snow * 0.95, cold_frost * mix(0.42, 0.78, far)), 0.0, 0.96);
    let backlit_atten = 1.0 - 0.85 * max(cold_frost * 0.75, local_snow);
    let backlit_col = mix(base_colour, colour, winter_amt);
    let backlit_tint = mix(vec3(1.9, 1.75, 0.45), vec3(0.90, 0.95, 1.0), winter_amt);
    if (arrives.x + arrives.y + arrives.z) > 0.0 {
        let h = normalize(sun + v + n * 1e-4);
        let blade_reached = mix(reached, 1.0, reach_lift);
        // On Low/Performance density (`grass_wider > 2.0`), distant blades (`far > 0.55`) are
        // already mostly meadow canopy, so one blended BRDF matches visually at half the ALU.
        if low_far {
            let blend_col = mix(colour * blade_reached, canopy_col, shade_far);
            lit = direct_brdf(blend_col, 0.0, final_rough, final_normal, sun, v, arrives, h, 0.0);
            let through = max(-dot(n, sun), 0.0) * mix(1.0, 0.6, input.ground.w)
                * select(1.0, 0.35, input.place.x > 1.5) * backlit_atten;
            lit += backlit_col * backlit_tint * through * arrives * (blade_reached * (1.0 - shade_far) / 3.14159265);
        } else {
            var blade_lit = vec3(0.0);
            if shade_far < 0.995 {
                let fp = clamp(1.0 - dot(v, h), 0.0, 1.0);
                let fp2 = fp * fp;
                let fresnel = (fp2 * fp2 * fp) * 0.5
                    * (1.0 - 0.85 * winter_amt);
                blade_lit = direct_brdf(colour, 0.0, rough, normal, sun, v, arrives, h, fresnel);
                // Edge on, a small mirror would throw back the whole Sun, which no soft blade does.
                blade_lit = min(blade_lit,
                    (colour / 3.14159265 + 0.05 * (1.0 - 0.85 * winter_amt)) * arrives);
                // What comes through a blade from the Sun on its other side is yellower than what
                // it throws back. Petals lie over one another and let less of it through.
                let through = max(-dot(n, sun), 0.0) * mix(1.0, 0.6, input.ground.w)
                    * select(1.0, 0.35, input.place.x > 1.5) * backlit_atten;
                blade_lit += backlit_col * backlit_tint * through * arrives / 3.14159265;
            }
            if shade_far > 0.001 {
                // As a part of a whole meadow it is lit as the ground there is. Each is worked out
                // by itself, because a normal half way between the two may face no light at all.
                let whole = direct_brdf(canopy_col, 0.0, canopy_rough, level, sun, v, arrives, h, 0.0);
                lit = mix(blade_lit * blade_reached, whole, shade_far);
            } else {
                lit = blade_lit * blade_reached;
            }
        }
    }
    // Directional electric-blue lightning illumination with a subtle, softly capped damp sheen.
    if gw.flash > 0.001 {
        let flash_col = vec3(0.48, 0.76, 1.28) * (gw.flash / 3.14159265);
        let view_lift = 1.0 - clamp(dot(normal, v), 0.0, 1.0);
        let damp_sheen = gw.wet * (1.0 - winter_cover) * (0.012 + 0.032 * view_lift * view_lift);
        let blade_flash = (colour + vec3(damp_sheen)) * flash_col * open;
        let canopy_flash = canopy_col * flash_col;
        let raw_flash = mix(blade_flash, canopy_flash, shade_far);
        let flash_cap = max(gw.flash * 0.22, 1.0);
        lit += raw_flash / (vec3(1.0) + raw_flash / flash_cap);
    }
    let occ_lift = clamp(max(local_snow * 1.05, cold_frost * mix(0.40, 0.76, far)), 0.0, 0.96);
    let occ = mix(mix(open, canopy_occ, shade_far), 0.94, occ_lift);
    let radiance = grass_radiance(input, final_colour, final_rough, final_normal, v, occ, lit);
    return FragmentOutput(radiance, motion_vector(plain), select(0.0, 1.0, plain.history_valid == 0u));
}

@fragment fn grass_fragment(input: GrassOutput) -> FragmentOutput {
    return grass_shade(input, false);
}
@fragment fn grass_shadowed_fragment(input: GrassOutput) -> FragmentOutput {
    return grass_shade(input, true);
}
