// Deterministic midpoint-jagged point along the lightning main channel (k = 0..48, top to ground).
fn bolt_trunk_point(k: u32, strike: vec3<f32>, seed: u32) -> vec3<f32> {
    let t = f32(k) / 48.0;
    let cloud_y = 320.0;
    let y = mix(cloud_y, 0.0, t);
    // Taper lateral jaggedness to 0 at ground impact and cloud origin.
    let env = sin(t * HALF_TURN);
    let coarse_a = rain_random(vec2(i32(k / 6u), 1), seed) - 0.5;
    let coarse_b = rain_random(vec2(i32(k / 6u) + 1, 1), seed) - 0.5;
    let coarse = mix(coarse_a, coarse_b, f32(k % 6u) / 6.0) * 34.0;
    let mid_a = rain_random(vec2(i32(k / 2u), 2), seed) - 0.5;
    let mid_b = rain_random(vec2(i32(k / 2u) + 1, 2), seed) - 0.5;
    let mid = mix(mid_a, mid_b, f32(k % 2u) * 0.5) * 11.0;
    let fine = (rain_random(vec2(i32(k), 3), seed) - 0.5) * 4.0;
    let jitter = (coarse + mid + fine) * env;
    return vec3(strike.x + jitter.x, y, strike.z + jitter.z);
}

// Branching HDR cloud-to-ground lightning bolt ribbons (48 trunk segments + 5 forks x 16 segments).
fn lightning_bolt(corner: vec2<f32>, number: u32) -> Drop {
    let seg = number - BOLT_FIRST;
    let power = falls.bolt.w;
    if power <= 0.01 || falls.bolt_meta.y == 0u { return nothing(); }
    let strike = vec3(falls.bolt.x, 0.0, falls.bolt.z);
    let seed = falls.bolt_meta.x;

    var p0: vec3<f32>;
    var p1: vec3<f32>;
    var width: f32;
    var bright: f32;
    if seg < 48u {
        p0 = bolt_trunk_point(seg, strike, seed);
        p1 = bolt_trunk_point(seg + 1u, strike, seed);
        width = 0.65 + 0.35 * (1.0 - f32(seg) / 48.0);
        bright = 1.0;
    } else {
        let fork_idx = (seg - 48u) / 16u;
        let sub = (seg - 48u) % 16u;
        let root_k = 7u + fork_idx * 7u;
        let origin = bolt_trunk_point(root_k, strike, seed);
        let dir_h = rain_random(vec2(i32(fork_idx), 17), seed);
        let ang = dir_h.x * 6.28318;
        let span = 38.0 + 35.0 * dir_h.y;
        let drop_h = 55.0 + 50.0 * dir_h.z;
        let fork_dir = vec3(cos(ang) * span, -drop_h, sin(ang) * span);
        let s0 = f32(sub) / 16.0;
        let s1 = f32(sub + 1u) / 16.0;
        let j0 = (rain_random(vec2(i32(sub), i32(fork_idx) + 30), seed) - 0.5) * 5.5 * s0;
        let j1 = (rain_random(vec2(i32(sub + 1u), i32(fork_idx) + 30), seed) - 0.5) * 5.5 * s1;
        p0 = origin + fork_dir * s0 + vec3(j0.x, 0.0, j0.z);
        p1 = origin + fork_dir * s1 + vec3(j1.x, 0.0, j1.z);
        width = mix(0.42, 0.14, s0);
        bright = mix(0.68, 0.18, s0);
    }

    let eye = view.camera_xyz_time.xyz;
    let mid = 0.5 * (p0 + p1);
    let far = ahead(mid);
    if far <= 0.5 { return nothing(); }
    let along = p1 - p0;
    let across = normalize(cross(along, mid - eye) + vec3(1e-4, 0.0, 0.0));
    let half_w = max(width, 2.2 * pixel_at(far));
    let end_p = select(p0, p1, corner.y > 0.0);
    var drop: Drop;
    drop.world = end_p + across * (half_w * corner.x);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(power * bright, -6.0);
    drop.light = vec3(0.0);
    drop.seed = seed;
    return drop;
}

// How many of six places round each lamp the weather reaches, in four bits for each lamp.
fn lamps_in_rain() -> u32 {
    var reached = 0u;
    for (var index = 0u; index < falls.laps.w; index++) {
        for (var side = 0u; side < 6u; side++) {
            let turn = f32(side) * HALF_TURN / 3.0;
            let at = falls.lamps[index].at_reach.xyz + 0.9 * vec3(cos(turn), -0.3, sin(turn));
            if !kept_off(at) { reached += 1u << (4u * index); }
        }
    }
    return reached;
}

@vertex fn drop_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) number: u32) -> Drop {
    let corner = vec2(f32(vertex & 1u), f32(vertex >> 1u)) * 2.0 - 1.0;
    if number == VEIL {
        var drop: Drop;
        drop.clip = vec4(corner, 0.5, 1.0);
        drop.shows = vec2(1.0, -2.0);
        drop.seed = lamps_in_rain();
        return drop;
    }
    if number >= BOLT_FIRST { return lightning_bolt(corner, number); }
    if number >= LEAVES_FIRST { return wind_leaf(corner, number); }
    if number >= SAND_FIRST { return sand_particle(corner, number); }
    if number >= SPINDRIFT { return spindrift_plume(corner, number); }
    if number >= SNOW_FIRST { return snowflake(corner, number); }
    if number >= SPLASHES { return splash(corner, number); }
    return streak(corner, number);
}

fn crown(at: vec2<f32>, life: f32, seed: u32, reach: f32) -> f32 {
    var cover = 0.0;
    let size = max(0.09 * (1.0 - 0.5 * life), reach);
    for (var piece = 0; piece < 5; piece++) {
        let thrown = rain_random(vec2(piece, 3), seed);
        let out = (f32(piece) - 2.0 + thrown.x - 0.5) * 0.42;
        let up = 1.9 + 1.5 * thrown.y;
        let flies = vec2(out * life * 0.9, up * life - 2.6 * life * life);
        cover = max(cover, 1.0 - smoothstep(0.4 * size, size, distance(at, flies)));
    }
    let rim = at / vec2(0.22 + 0.7 * life, 0.3);
    let sheet = (1.0 - smoothstep(0.6, 1.0, length(rim))) * (1.0 - smoothstep(0.0, 0.45, life));
    return max(cover * 0.9, sheet * 0.55) * (1.0 - smoothstep(0.75, 1.0, life));
}

// Fullscreen volumetric atmosphere pass:
// 1. Height-stratified, wind-drifted volumetric fog/mist with true shadow-cascade Sun shafts & lamp cones.
// 2. Rain curtain veil with volumetric lamp glow.
// 3. Billowing amber dust/sandstorm veil & cold blizzard snow haze.
// 4. Intra-cloud / sheet lightning sky glow.
fn veil(pixel: vec4<f32>, reached: u32) -> vec4<f32> {
    let eye = view.camera_xyz_time.xyz;
    let uv = pixel.xy * view_aux.viewport_inv_viewport.zw;
    let ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let raw_depth = textureLoad(scene_depth, vec2<i32>(pixel.xy), 0);
    let is_sky = raw_depth <= 1e-5;
    let deep = max(raw_depth, 1e-6);
    let h = view_aux.inverse_view_proj * vec4(ndc, deep, 1.0);
    let ray = h.xyz / h.w - eye;
    let far = select(length(ray), 450.0, is_sky);
    let way = ray / max(length(ray), 1e-4);

    var scatter_sum = vec3(0.0);
    var trans = 1.0;

    // Interleaved gradient dither removes banding across fog raymarch steps cleanly under TAAU/MetalFX.
    let dither = fract(52.9829189 * fract(dot(pixel.xy, vec2(0.06711056, 0.00583715))));

    // A. Volumetric ground fog / valley mist with true shadow-cascade Sun shafts!
    let fog_density = falls.medium.x;
    if fog_density > 0.005 {
        let fog_base = falls.wind_meta.z;
        let fog_scale_h = max(falls.wind_meta.w, 4.0);
        let sigma_base = 0.003 + 0.024 * fog_density * fog_density;
        let march_max = min(far, 180.0);
        let steps = max(falls.bolt_meta.z, 8u);
        let step_len = march_max / f32(steps);
        let sun_dir = light.direction_to_light.xyz;
        let cos_sun = dot(way, sun_dir);
        let phase_sun = 0.25 / (4.0 * HALF_TURN) + 0.75 * hg_phase(cos_sun, 0.66);
        let detail = falls.snow_laps.w;
        let amb_base = (0.68 * late_ambient(eye + way * min(far, 20.0), vec3(0.0, 1.0, 0.0), 1.0)
            + 0.32 * late_ambient(eye + way * min(far, 20.0), vec3(0.0, -1.0, 0.0), 1.0)) / HALF_TURN;
        let flash_amb = vec3(0.74, 0.86, 1.06) * (falls.bolt.w * 20000.0 / HALF_TURN);

        for (var i = 0u; i < steps; i++) {
            let t = (f32(i) + dither) * step_len;
            let pos = eye + way * t;
            let height_above = max(pos.y - fog_base, 0.0);
            let h_falloff = exp(-height_above / fog_scale_h);
            // Wind-drifted wispy turbulence makes mist roll and billow past trees and water.
            let drift = pos.xz - falls.air.xy * 0.42;
            let wisp1 = rain_noise(drift * 0.048 + vec2(pos.y * 0.08, -pos.y * 0.05));
            let wisp2 = rain_noise(drift * 0.13 - vec2(falls.air.z * 0.05, pos.y * 0.14));
            let local_sigma = sigma_base * h_falloff * (0.58 + 0.55 * wisp1 + 0.30 * wisp2);
            if local_sigma < 1e-5 { continue; }
            let d_tau = local_sigma * step_len;
            let step_t = exp(-d_tau);
            var sun_in = vec3(0.0);
            if detail >= 1u {
                // Real volumetric Sun shadow-cascade shafts!
                sun_in = late_sunlight(pos) * (phase_sun * 1.45);
            } else {
                sun_in = sun_irradiance(pos) * (phase_sun * 0.65);
            }
            let in_scatter = (amb_base * 0.88 + sun_in + flash_amb) * vec3(0.94, 0.97, 1.02);
            scatter_sum += trans * in_scatter * (1.0 - step_t);
            trans *= step_t;
            if trans < 0.02 { break; }
        }
        // Analytic far fog tail beyond 180 m out to sky/horizon (height-bounded so upper sky stays clear!).
        if far > 180.0 && trans > 0.02 {
            let tail_len = min(far - 180.0, 260.0);
            let mid_y = max((eye.y + way.y * (180.0 + 0.5 * tail_len)) - fog_base, 0.0);
            let tail_tau = sigma_base * exp(-mid_y / fog_scale_h) * tail_len * 0.85;
            let tail_t = exp(-tail_tau);
            let tail_col = (amb_base * 0.90 + sun_irradiance(eye) * phase_sun * 0.45 + flash_amb) * vec3(0.94, 0.97, 1.02);
            scatter_sum += trans * tail_col * (1.0 - tail_t);
            trans *= tail_t;
        }
    }

    // B. Wind-driven dust / sandstorm ochre veil (low-hugging, billowing in gusts).
    let dust = falls.medium.y;
    if dust > 0.01 && trans > 0.02 {
        let dust_h = 26.0;
        let dust_dist = min(far, 220.0);
        let mid_p = eye + way * (0.45 * dust_dist);
        let h_fac = exp(-max(mid_p.y + 1.0, 0.0) / dust_h);
        let gust1 = rain_noise((mid_p.xz - falls.air.xy * 0.85) * 0.045);
        let gust2 = rain_noise((mid_p.xz - falls.air.xy * 1.25) * 0.11 + vec2(4.2, 9.1));
        let dust_tau = (0.004 + 0.020 * dust * dust) * dust_dist * h_fac * (0.55 + 0.55 * gust1 + 0.35 * gust2);
        let dust_t = exp(-dust_tau);
        let cos_sun = dot(way, light.direction_to_light.xyz);
        let dust_phase = 0.22 / (4.0 * HALF_TURN) + 0.78 * hg_phase(cos_sun, 0.58);
        let dust_tint = vec3(0.86, 0.62, 0.36);
        let dust_amb = (0.65 * late_ambient(mid_p, vec3(0.0, 1.0, 0.0), 1.0) + 0.35 * late_ambient(mid_p, vec3(0.0, -1.0, 0.0), 1.0)) / HALF_TURN;
        let dust_sun = sun_irradiance(mid_p) * dust_phase * 1.1;
        scatter_sum += trans * (dust_amb * 0.85 + dust_sun) * dust_tint * (1.0 - dust_t);
        trans *= dust_t;
    }

    // C. Rain & blizzard distance curtains (shelter-aware near camera) + volumetric local lamp halos.
    let rain_w = falls.goes.w;
    let snow_w = falls.snow_goes.w;
    let hides = VEIL_HIDES * rain_w + 0.0072 * snow_w;
    if hides > 1e-5 && trans > 0.02 {
        var falls_through = 0.0;
        for (var step = 0; step < 4; step++) {
            let start = VEIL_NEAR * f32(step) / 4.0;
            let long = clamp(far - start, 0.0, VEIL_NEAR / 4.0);
            if long > 0.0 && !kept_off(eye + way * (start + 0.5 * long)) { falls_through += long; }
        }
        let beyond = max(far - VEIL_NEAR, 0.0);
        falls_through += beyond / (1.0 + beyond * max(way.y, 0.0) / VEIL_HIGH);
        let near_curtain = rain_noise(((eye + way * min(far, 40.0)).xz - falls.air.xy) / 14.0);
        let far_curtain = rain_noise(((eye + way * min(far, 140.0)).xz - falls.air.xy) / 37.0);
        let precip_t = exp(-hides * falls_through * (0.55 + 0.4 * near_curtain + 0.5 * far_curtain));
        let at = eye + way * min(far, VEIL_NEAR);
        let tint = mix(vec3(0.92, 0.95, 1.0), vec3(0.88, 0.92, 0.98), clamp(snow_w, 0.0, 1.0));
        scatter_sum += trans * 0.82 * sky_light(at) * tint * (1.0 - precip_t);
        trans *= precip_t;
    }

    // D. Volumetric local lamp glow / light cones in fog, rain, snow, and dust.
    let lamp_medium = max(hides, max(0.018 * fog_density, 0.012 * dust));
    if lamp_medium > 1e-4 {
        var glow = vec3(0.0);
        for (var index = 0u; index < falls.laps.w; index++) {
            let lamp = falls.lamps[index];
            let to = lamp.at_reach.xyz - eye;
            let along = clamp(dot(to, way), 0.0, far);
            let passes = eye + way * along;
            let off = max(distance(passes, lamp.at_reach.xyz), 0.14);
            let wet = select(1.0, f32((reached >> (4u * index)) & 15u) / 6.0, fog_density < 0.12 && dust < 0.15);
            if off >= lamp.at_reach.w || wet == 0.0 { continue; }
            let toward = (passes - lamp.at_reach.xyz) / off;
            let beam = clamp((dot(toward, lamp.toward_inner.xyz) - lamp.light_outer.w)
                / max(lamp.toward_inner.w - lamp.light_outer.w, 1e-4), 0.0, 1.0);
            let ends = 1.0 - off / lamp.at_reach.w;
            let path = atan((far - along) / off) + atan(along / off);
            glow += lamp.light_outer.rgb * (wet * beam * ends * ends * lamp_medium * path / off);
        }
        scatter_sum += glow / (4.5 * HALF_TURN);
    }

    // E. Sheet-lightning sky & cloud-base illumination around the active strike azimuth.
    if falls.bolt.w > 0.005 {
        let strike_dir = normalize(vec3(falls.bolt.x - eye.x, 120.0, falls.bolt.z - eye.z));
        let align = max(dot(way, strike_dir), 0.0);
        let sky_glow = select(0.18, 1.0, is_sky) * smoothstep(-0.08, 0.35, way.y);
        let sheet = falls.bolt.w * sky_glow * (0.25 + 1.8 * pow(align, 3.0));
        scatter_sum += vec3(0.68, 0.82, 1.05) * (sheet * 4200.0 / HALF_TURN);
    }

    return vec4(scatter_sum, clamp(1.0 - trans, 0.0, 1.0));
}

@fragment fn drop_fragment(drop: Drop) -> Output {
    let reach = max(length(dpdx(drop.local)), length(dpdy(drop.local)));
    let mode = drop.shows.y;
    if mode < -1.5 && mode > -2.5 {
        let veiled = veil(drop.clip, drop.seed);
        return Output(vec4(veiled.rgb * scene_storage_scale(), veiled.a), vec4(0.0), vec4(0.0));
    }

    let deep = textureLoad(scene_depth, vec2<i32>(drop.clip.xy), 0);
    if deep > drop.clip.z { discard; }

    // Branching HDR lightning bolt plasma core + ionized corona.
    if mode < -5.5 {
        let across = abs(drop.local.x);
        let core = exp(-across * across * 28.0);
        let corona = exp(-across * across * 3.8) * 0.45;
        let cover = clamp(core + corona, 0.0, 1.0) * drop.shows.x;
        if cover < 0.004 { discard; }
        let hdr = (vec3(0.95, 0.98, 1.0) * (core * 260000.0) + vec3(0.45, 0.62, 1.05) * (corona * 52000.0)) * drop.shows.x;
        return Output(vec4(hdr * scene_storage_scale(), cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
    }

    // Wind-blown tumbling organic forest leaf.
    if mode < -4.5 {
        let x = drop.local.x;
        let y = drop.local.y;
        // Pointed almond leaf silhouette.
        let width_at_x = max(0.0, (1.0 - x * x) * (0.85 - 0.25 * x));
        let edge = 1.0 - smoothstep(width_at_x - 0.15, width_at_x + 0.05, abs(y));
        let cover = edge * drop.shows.x;
        if cover < 0.04 { discard; }
        let hue = rain_random(vec2(i32(drop.seed), 4), 31u);
        // Natural forest autumn palette: olive-green, golden ochre, warm russet.
        var leaf_albedo = mix(vec3(0.18, 0.26, 0.07), vec3(0.55, 0.34, 0.07), hue.x);
        leaf_albedo = mix(leaf_albedo, vec3(0.44, 0.14, 0.04), smoothstep(0.55, 0.95, hue.y));
        let vein = 1.0 - 0.22 * exp(-abs(y) * 14.0);
        let lit = (drop.light + sky_light(drop.world) * 1.15) * leaf_albedo * vein;
        let air = late_air(drop.world, drop.clip);
        let colour = (lit * air.transmission + air.scatter) * scene_storage_scale();
        return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
    }

    // Saltating sand & dust streak.
    if mode < -3.5 {
        let r2 = dot(drop.local, drop.local);
        let soft = exp(-r2 * 2.6) * (1.0 - smoothstep(0.65, 1.0, r2));
        let cover = soft * drop.shows.x;
        if cover < 0.004 { discard; }
        let sand_tint = vec3(0.84, 0.60, 0.35);
        let air = late_air(drop.world, drop.clip);
        let colour = ((drop.light + sky_light(drop.world)) * sand_tint * air.transmission + air.scatter) * scene_storage_scale();
        return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
    }

    // Snowflake or ground spindrift plume.
    if mode < -2.5 {
        let r2 = dot(drop.local, drop.local);
        let flake = exp(-r2 * 3.1) * (1.0 - smoothstep(0.55, 1.0, r2));
        let cover = flake * drop.shows.x;
        if cover < 0.004 { discard; }
        let snow_tint = vec3(0.92, 0.95, 1.0);
        let air = late_air(drop.world, drop.clip);
        let colour = ((drop.light + sky_light(drop.world) * 1.12) * snow_tint * air.transmission + air.scatter) * scene_storage_scale();
        return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
    }

    // Rain splash crown or falling rain streak.
    var cover: f32;
    if mode >= 0.0 {
        if drop.local.y < 0.0 { discard; }
        cover = crown(drop.local, mode, drop.seed, 0.6 * reach);
    } else {
        let edge = 1.0 - drop.local.x * drop.local.x;
        cover = edge * smoothstep(-1.0, -0.2, -drop.local.y) * smoothstep(1.0, 0.9, abs(drop.local.y));
    }
    cover *= drop.shows.x;
    if cover < 0.003 { discard; }
    let air = late_air(drop.world, drop.clip);
    let colour = ((drop.light + sky_light(drop.world)) * air.transmission + air.scatter) * scene_storage_scale();
    return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
}
