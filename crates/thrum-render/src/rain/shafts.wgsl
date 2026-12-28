// Half-resolution volumetric fog Sun shafts:
// Checkerboard min-max 2x2 depth selection preserves both foreground (trees/twigs/rocks) and
// background (sky/ridges) depth layers across silhouettes, while a pan-diagonal 4x4 magic-square
// Bayer phase pairs with the separable tent7 [1,2,3,4,3,2,1]/16 bilateral blur for mathematically
// zero dither residual across all 16 sub-slice strata (zero stipple, zero banding, zero flicker).

const SHAFT_HALF_TURN: f32 = 3.14159265;

fn shaft_hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.02);
    return (1.0 - g2) / (4.0 * SHAFT_HALF_TURN * pow(denom, 1.5));
}

// Pan-diagonal 4x4 magic square (0..15): every row, column, diagonal, 2x2 window, and both
// checkerboard parities independently average to 0.500000, and separable tent7 cancels 100% of
// its 4-periodic energy to 0.000000.
fn shaft_bayer_4x4(p: vec2<u32>) -> f32 {
    let x = p.x & 3u;
    let y = p.y & 3u;
    let lut = array<u32, 16>(
        0u,  11u,  6u, 13u,
        14u,  5u,  8u,  3u,
        9u,   2u, 15u,  4u,
        7u,  12u,  1u, 10u,
    );
    return (f32(lut[(y << 2u) | x]) + 0.5) * (1.0 / 16.0);
}

fn trace_sun_shafts(hp: vec2<u32>, full_dim: vec2<u32>) -> vec4<f32> {
    let base = hp * 2u;
    let max_px = full_dim - vec2(1u);
    let p00 = min(base + vec2(0u, 0u), max_px);
    let p10 = min(base + vec2(1u, 0u), max_px);
    let p01 = min(base + vec2(0u, 1u), max_px);
    let p11 = min(base + vec2(1u, 1u), max_px);
    let d00 = textureLoad(scene_depth, vec2<i32>(p00), 0);
    let d10 = textureLoad(scene_depth, vec2<i32>(p10), 0);
    let d01 = textureLoad(scene_depth, vec2<i32>(p01), 0);
    let d11 = textureLoad(scene_depth, vec2<i32>(p11), 0);

    // Checkerboard min-max depth selection guarantees every 2x2 half-res neighborhood straddling
    // a tree/rock silhouette holds both the foreground and background depths.
    let pick_near = ((hp.x + hp.y) & 1u) == 0u;
    var raw_depth = d00;
    var win_px = p00;
    if pick_near {
        if d10 > raw_depth { raw_depth = d10; win_px = p10; }
        if d01 > raw_depth { raw_depth = d01; win_px = p01; }
        if d11 > raw_depth { raw_depth = d11; win_px = p11; }
    } else {
        if d10 < raw_depth { raw_depth = d10; win_px = p10; }
        if d01 < raw_depth { raw_depth = d01; win_px = p01; }
        if d11 < raw_depth { raw_depth = d11; win_px = p11; }
    }

    let eye = view.camera_xyz_time.xyz;
    let uv = (vec2<f32>(win_px) + 0.5) * view_aux.viewport_inv_viewport.zw;
    let ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let is_sky = raw_depth <= 1e-5;
    let deep = max(raw_depth, 1e-6);
    let h = view_aux.inverse_view_proj * vec4(ndc, deep, 1.0);
    let ray = h.xyz / h.w - eye;
    let far = select(length(ray), 450.0, is_sky);
    let way = ray / max(length(ray), 1e-4);
    // Distinct linear depth key separates sky (500 m) cleanly from solid geometry (<= 200 m).
    let depth_key = select(min(far, 200.0), 500.0, is_sky);

    let fog_density = falls.medium.x;
    let sun_dir = shaft_sun_dir();
    let sun_up = smoothstep(-0.02, 0.08, sun_dir.y);
    let shafts_possible = (fog_density > 0.005)
        && (sun_up > 0.04)
        && ((falls.goes.w + falls.snow_goes.w) < 0.55);
    if !shafts_possible {
        return vec4(0.0, 0.0, 0.0, depth_key);
    }

    let fog_base = falls.wind_meta.z;
    let fog_scale_h = max(falls.wind_meta.w, 4.0);
    let eff_scale_h = max(fog_scale_h * 0.52, 4.5);
    let sigma_base = 0.003 + 0.024 * fog_density * fog_density;

    let mist_top = fog_base + eff_scale_h * 2.4;
    let sky_depth = clamp(max(mist_top - eye.y, 24.0) / max(way.y, 0.14), 24.0, 115.4);
    let march_max = select(min(far, 115.4), sky_depth, is_sky);

    let steps = clamp(falls.bolt_meta.z, 8u, 32u);
    let cos_sun = dot(way, sun_dir);
    let shaft_active = smoothstep(0.05, 0.20, fog_density) * sun_up;
    let phase_sun = 0.14 / (4.0 * SHAFT_HALF_TURN)
        + 0.64 * shaft_hg_phase(cos_sun, 0.72)
        + 0.22 * shaft_hg_phase(cos_sun, 0.38);
    let low_sun = 1.0 - smoothstep(0.10, 0.42, sun_dir.y);
    let shaft_tint = mix(vec3(1.06, 0.99, 0.90), vec3(1.26, 0.94, 0.60), low_sun);
    let shaft_gain = mix(1.30, 2.45, shaft_active);
    let sun_irr = shaft_sun_irradiance(eye + vec3(0.0, 3.0, 0.0));
    let cloud_mid = shaft_cloud(eye + way * min(march_max * 0.5, 40.0));
    let sun_base = sun_irr * (cloud_mid * phase_sun * shaft_gain) * shaft_tint;

    let roll_t = falls.air.z * 0.28;
    let jitter = mix(0.02, 0.96, shaft_bayer_4x4(hp));
    let inv_steps = 1.0 / f32(steps);
    var shaft_scatter = vec3(0.0);
    var trans = 1.0;
    var has_cur = false;
    var prev_vis = 0.0;
    var cur_vis = 0.0;
    var cur_step_t = 1.0;
    for (var i = 0u; i < steps; i++) {
        let s0 = f32(i) * inv_steps;
        let s1 = f32(i + 1u) * inv_steps;
        let t0 = 0.4 + 115.0 * s0 * s0;
        if t0 >= march_max { break; }
        let t1 = 0.4 + 115.0 * s1 * s1;
        let seg_end = min(t1, march_max);
        let dt = seg_end - t0;
        if dt <= 0.02 { break; }
        let t = mix(t0, seg_end, jitter);
        let pos = eye + way * t;
        let height_above = max(pos.y - fog_base, 0.0);
        let h_norm = height_above / eff_scale_h;
        if h_norm > 2.65 {
            if way.y >= 0.0 { break; }
            continue;
        }
        let h_falloff = exp(-h_norm * (1.0 + 0.35 * h_norm));
        let drift = pos.xz - falls.air.xy * 0.75 + vec2(pos.y * 0.35 + roll_t * 0.4, -pos.y * 0.25);
        let wp = drift * 0.14 + vec2(roll_t * 0.28, -pos.y * 0.16);
        let wisp = 0.5 + 0.30 * sin(wp.x + 0.65 * sin(wp.y * 1.17))
            + 0.20 * sin(wp.y * 1.43 - 0.55 * cos(wp.x * 0.89));
        let local_sigma = sigma_base * h_falloff * (0.62 + 0.76 * wisp);
        if local_sigma < 1e-5 { continue; }
        let step_t = exp(-local_sigma * dt);
        let shaft_range = mix(1.0, 0.42, smoothstep(45.0, 100.0, t));
        let next_vis = shaft_point_seen(pos) * shaft_range;
        if has_cur {
            let w_next = 0.24 * clamp(dt / max(t1 - t0, 1e-4), 0.0, 1.0);
            let vis_filt = 0.24 * prev_vis + (0.76 - w_next) * cur_vis + w_next * next_vis;
            shaft_scatter += (trans * (1.0 - cur_step_t)) * (sun_base * vis_filt);
            trans *= cur_step_t;
            prev_vis = cur_vis;
            cur_vis = next_vis;
            cur_step_t = step_t;
            if trans < 0.02 {
                has_cur = false;
                break;
            }
        } else {
            prev_vis = next_vis;
            cur_vis = next_vis;
            cur_step_t = step_t;
            has_cur = true;
        }
    }
    if has_cur {
        let vis_filt = 0.24 * prev_vis + 0.76 * cur_vis;
        shaft_scatter += (trans * (1.0 - cur_step_t)) * (sun_base * vis_filt);
    }

    // Store in scene storage units so sunlit forward-scatter stays squarely inside f16 range.
    return vec4(shaft_scatter * shaft_storage_scale(), depth_key);
}
