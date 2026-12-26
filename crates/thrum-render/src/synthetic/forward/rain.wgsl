// What weather does to any opaque surface:
// - Rain: fills pores (darkening porous materials), lays a specular film, routes overland runoff
//   rivulets down slopes, pools puddles in level/hollow ground, and rings them with falling drops.
// - Freezing & frost: freezes standing puddles into cracked glossy ice with frosted rims, coats
//   cold damp surfaces in crystalline hoarfrost, and thaws cleanly into glistening meltwater.
// - Snow: accumulates on open upward-facing surfaces (stopped by roofs via the slanted precipitation
//   depth map), sheds from steep cliffs, sculpts wind-aligned snow drifts & sastrugi ridges piling
//   in hollows and leeward slopes, and melts back through wet slush.
// - Dust: lightly coats dry exposed ground in sandstorms.

// Texels between a place and those round it that say whether it is a hollow: the better part of a metre.
const RAIN_HOLLOW: i32 = 9;

struct RainReach {
    // The share of precipitation that comes through.
    open: f32,
    // Whether the surface is itself what stands in the precipitation's way here, and not somebody who walks there.
    stands: bool,
    // How far the ground round it is above it, in metres.
    hollow: f32,
}

fn rain_depth(texel: vec2<i32>) -> f32 {
    let at = clamp(texel, vec2(0), vec2(i32(SHADOW_RAIN_SIZE) - 1));
    return textureLoad(shadow_maps, at + vec2(0, i32(SHADOW_REFRACTED_SIZE)), SHADOW_HEIGHT_LAYER, 0);
}

fn rain_reach(at: vec3<f32>, facing: vec3<f32>) -> RainReach {
    let metrics = shadows.rain_metrics;
    let range = distance(at, shadows.eye.xyz);
    if metrics.x <= 0.0 || range >= metrics.x { return RainReach(1.0, true, 0.0); }
    let lifted = at + 2.0 * metrics.y * facing;
    let p = (shadows.rain_view_proj * vec4(lifted, 1.0)).xyz;
    let centre = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE) - 0.5;
    let first = floor(centre);
    let part = centre - first;
    var open = 0.0;
    var nearest = 1.0;
    for (var corner = 0u; corner < 4u; corner++) {
        let offset = vec2(f32(corner & 1u), f32(corner >> 1u));
        let depth = rain_depth(vec2<i32>(first + offset));
        let weight = mix(1.0 - part, part, offset);
        open += weight.x * weight.y * f32(depth <= p.z + metrics.w);
        nearest = min(nearest, abs(depth - p.z));
    }
    var hollow = 0.0;
    let stands = nearest < 4.0 * metrics.y * metrics.z;
    if stands && facing.y > 0.65 {
        // Opposite places are taken together, so a slope is no hollow. One beside a step is not asked.
        let middle = vec2<i32>(round(centre));
        let here = rain_depth(middle);
        for (var way = 0u; way < 2u; way++) {
            let step = select(vec2(RAIN_HOLLOW, 0), vec2(0, RAIN_HOLLOW), way == 1u);
            let sides = (vec2(rain_depth(middle + step), rain_depth(middle - step)) - here) / metrics.z;
            if all(abs(sides) < vec2(0.45)) { hollow += 0.25 * (sides.x + sides.y); }
        }
    }
    let far = smoothstep(0.75 * metrics.x, metrics.x, range);
    return RainReach(mix(open, 1.0, far), stands, hollow * (1.0 - far));
}

struct RainWetted {
    base: vec3<f32>,
    metalness: f32,
    roughness: f32,
    normal: vec3<f32>,
    snow: f32,
    ice: f32,
}

fn weather_wind_dir() -> vec2<f32> {
    let w = shadows.weather_wind.xy;
    let len = length(w);
    return select(vec2(1.0, 0.0), w / max(len, 1e-4), len > 0.05);
}

fn rain_wetted(at: vec3<f32>, facing: vec3<f32>, base: vec3<f32>, metalness: f32, roughness: f32,
               normal: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> RainWetted {
    var out = RainWetted(base, metalness, roughness, normal, 0.0, 0.0);
    let wet = shadows.rain_state.x;
    let falling = shadows.rain_state.y;
    let clock = shadows.rain_state.z;
    let temp = shadows.rain_state.w;
    let snow_cover = shadows.weather_surface.x;
    let ice_cover = shadows.weather_surface.y;
    let melt = shadows.weather_surface.z;
    let detail = shadows.weather_surface.w;
    let dust = shadows.rain_from.w;

    // Downward-facing undersides (ceilings, eaves, soffits, beam bottoms) stay 100% dry, bare, and matte.
    if facing.y <= -0.05 || (wet <= 0.0 && falling <= 0.0 && snow_cover <= 0.0 && ice_cover <= 0.0 && dust <= 0.0) {
        return out;
    }

    // Separate upward surfaces from vertical walls:
    // - Upward faces (facing.y >= 0.05) receive top rain, puddles, runoff, frost, snow, and dust.
    // - Vertical walls (-0.05 < facing.y < 0.05) only get wind-driven rain dampness/streaks on their
    //   windward face, never on ceilings or downward overhangs.
    let wall_ok = smoothstep(-0.05, -0.005, facing.y);
    let top_up = smoothstep(0.05, 0.28, facing.y);
    let windward_wall = wall_ok * (1.0 - top_up)
        * smoothstep(0.02, 0.30, max(dot(facing.xz, shadows.rain_from.xz), 0.0));
    let top_catch = top_up * smoothstep(-0.05, 0.35, dot(facing, shadows.rain_from.xyz));
    let faces_precip = clamp(top_catch + windward_wall * 0.78, 0.0, 1.0);

    // Splashes and drift feathering keep edges natural without smearing deeply under a shed roof.
    let fray_amp = mix(0.42, 0.22, snow_cover);
    let fray = vec2(rain_noise(at.xz * 2.3), rain_noise(at.zx * 2.3 + 31.0)) - 0.5;
    let reach = rain_reach(at + vec3(fray.x, 0.0, fray.y) * (fray_amp * max(facing.y, 0.0)), facing);
    let exposed = reach.open;
    let exposed_up = exposed * top_up;
    let caught = exposed * faces_precip;
    let footprint = sqrt(max(length(dx) * length(dy), 1e-8));

    var pattern = 0.5;
    if reach.stands {
        pattern = 0.65 * rain_noise(at.xz * 0.45 + 0.3 * at.y)
            + 0.35 * rain_noise(at.zx * 1.7 + at.y);
    }

    // 1. Dry wind-blown ochre sand / dust settling on exposed horizontal surfaces in dust storms.
    if dust > 0.10 && wet < 0.28 && snow_cover < 0.25 && exposed_up > 0.005 {
        let flat = smoothstep(0.50, 0.90, facing.y);
        let wind_dir = weather_wind_dir();
        let wind_perp = vec2(-wind_dir.y, wind_dir.x);
        let along = dot(at.xz, wind_dir);
        let across = dot(at.xz, wind_perp);
        let streak = rain_noise(vec2(along * 0.22, across * 1.15));
        let grain = rain_noise(at.xz * 4.5 + at.y * 2.0);
        let dry_share = clamp(1.0 - wet * 3.5, 0.0, 1.0) * (1.0 - smoothstep(0.05, 0.25, snow_cover));
        let dust_mask = exposed_up * flat * smoothstep(0.10, 0.90, dust)
            * (0.28 + 0.36 * streak + 0.14 * grain) * dry_share;
        let sand_albedo = vec3(0.48, 0.35, 0.20);
        out.base = mix(out.base, sand_albedo, clamp(dust_mask * 0.58, 0.0, 0.62));
        out.roughness = mix(out.roughness, max(out.roughness, 0.88), clamp(dust_mask * 0.72, 0.0, 0.75));
        out.metalness = mix(out.metalness, out.metalness * 0.55, clamp(dust_mask * 0.60, 0.0, 0.60));
    }

    // 2. Rain wetting: porous absorption/saturation, specular film, sloped runoff rivulets, and puddles.
    var pool = 0.0;
    if (wet > 0.0 || melt > 0.0) && caught > 0.004 {
        let eff_wet = clamp(max(wet, melt * 0.85), 0.0, 1.0);
        let pores = caught * smoothstep(0.0, 0.45, 1.25 * eff_wet - 0.3 * pattern);
        let film = caught * smoothstep(0.18, 0.92, 1.22 * eff_wet - 0.38 * pattern);
        let porous = clamp((roughness - 0.28) / 0.45, 0.0, 1.0) * (1.0 - metalness);
        // Water in pores traps light via total internal reflection, darkening porous soils/stone/wood/cloth.
        let soaked = 0.98 * 0.40 * out.base / max(vec3(0.01), vec3(1.0) - 0.60 * out.base);
        out.base = mix(out.base, soaked, pores * porous);
        out.roughness = mix(out.roughness, min(out.roughness, 0.10 + 0.22 * out.roughness), film);
        out.normal = normalize(mix(out.normal, facing, 0.45 * film));

        // Wind-driven vertical rain streaks on exposed windward walls (never on ceilings/undersides).
        if windward_wall > 0.05 && falling > 0.05 && detail >= 1.0 {
            let wall_across = dot(at.xz, vec2(-facing.z, facing.x));
            let w_streak = rain_noise(vec2(wall_across * 6.5, at.y * 1.15 + clock * 1.6));
            let drip = exposed * windward_wall * falling
                * smoothstep(0.58, 0.84, w_streak)
                * (1.0 - smoothstep(0.03, 0.18, footprint));
            if drip > 0.01 {
                out.base = mix(out.base, 0.76 * soaked, drip * 0.45);
                out.roughness = mix(out.roughness, 0.08, drip * 0.72);
            }
        }

        // Overland runoff rivulets streaming downhill on sloped stone ramps, rocks, and roofs.
        // Covers 10..55 deg slopes cleanly, giving full strength across a 16 deg ramp (facing.y = 0.961).
        let sloped = smoothstep(0.35, 0.78, facing.y) * (1.0 - smoothstep(0.972, 0.992, facing.y));
        let runoff_drive = max(falling, max(0.0, eff_wet - 0.35) * 1.35)
            * (1.0 - smoothstep(0.15, 0.55, ice_cover));
        if sloped > 0.01 && runoff_drive > 0.02 && detail >= 1.0 {
            let down_raw = vec3(0.0, -1.0, 0.0) - facing * (-facing.y);
            let down_len = length(down_raw);
            if down_len > 0.05 {
                let down = down_raw / down_len;
                let across = normalize(cross(facing, down));
                let s_along = dot(at, down);
                let s_across = dot(at, across);
                let warp = 0.18 * sin(s_along * 2.6 + rain_noise(vec2(s_across * 2.2, s_along * 0.7)) * 5.5);
                let speed = (0.75 + 1.45 * down_len) * (0.48 + 0.88 * runoff_drive);
                let lane = (s_across + warp) * 3.8 + 0.35 * rain_noise(vec2(s_across * 1.8, s_along * 0.45));
                let lane_f = fract(lane);
                let braid = smoothstep(0.60, 0.92, 1.0 - abs(2.0 * lane_f - 1.0));
                let pulse = rain_noise(vec2((s_across + warp) * 4.5, s_along * 2.6 - clock * speed * 1.9));
                let fine = rain_noise(vec2((s_across - warp * 0.5) * 7.8 + 11.0, s_along * 1.6 - clock * speed * 1.4));
                let rivulet_raw = max(braid * (0.55 + 0.45 * pulse), smoothstep(0.60, 0.84, fine) * 0.75);
                let rivulet = caught * sloped * runoff_drive * rivulet_raw
                    * (1.0 - smoothstep(0.04, 0.22, footprint));
                if rivulet > 0.01 {
                    let cross_ridge = (lane_f - 0.5) * 0.55;
                    let flow_ripple = (pulse - 0.5) * 0.30;
                    out.base = mix(out.base, 0.58 * soaked, rivulet * 0.68);
                    out.roughness = mix(out.roughness, 0.032, rivulet * 0.94);
                    out.normal = normalize(out.normal + (across * cross_ridge + down * flow_ripple) * rivulet);
                }
            }
        }

        // Standing puddles in level or hollow upward-facing ground.
        let level = smoothstep(0.976, 0.995, facing.y);
        if reach.stands && level > 0.0 {
            let stood = mix(-0.12, 0.52, smoothstep(0.22, 0.95, eff_wet))
                + clamp(9.0 * reach.hollow, -0.4, 0.52);
            pool = caught * top_up * level * smoothstep(0.0, 0.055, stood - pattern);
            if pool > 0.0 {
                let rings = rain_rings(at.xz, footprint);
                out.base = mix(out.base, 0.52 * soaked, pool);
                out.roughness = mix(out.roughness, min(out.roughness, 0.035 + rings.z), pool);
                out.normal = normalize(mix(out.normal, normalize(vec3(-rings.x, 1.0, -rings.y)), pool));
            }
        }
    }

    // 3. Puddle freezing & cold surface hoarfrost / rime glaze (upward surfaces only).
    if exposed_up > 0.005 && (ice_cover > 0.05 || (temp < 1.0 && wet > 0.05)) {
        let cold = clamp((1.0 - temp) / 6.0, 0.0, 1.0);
        let thaw_open = smoothstep(0.05, 0.45, melt);
        // Freeze flat puddles into frosted/translucent ice sheets that visibly thaw back into glossy dark pools.
        if pool > 0.02 && ice_cover > 0.05 {
            let rim_bias = (1.0 - pool) * 0.28;
            let puddle_ice = smoothstep(0.05, 0.52, ice_cover + rim_bias);
            let vor = weather_voronoi(at.xz * 4.2 + vec2(pattern * 0.35));
            let detail_fade = 1.0 - smoothstep(0.03, 0.22, footprint);
            let crack = (1.0 - smoothstep(0.0, 0.065, vor.x)) * detail_fade;
            let rim_frost = smoothstep(0.0, 0.40, puddle_ice) * (1.0 - smoothstep(0.40, 0.92, puddle_ice))
                + (1.0 - smoothstep(0.02, 0.35, pool)) * 0.55;
            let crystal_grain = rain_noise(at.xz * 22.0 + vec2(3.7, 8.1));
            // Active melt opens dark glossy meltwater pools across the frozen sheet.
            let thaw_pool = thaw_open * smoothstep(0.10, 0.72, pattern + 0.25 * melt);
            let blend_ice = pool * puddle_ice * (1.0 - 0.88 * thaw_pool);
            let ice_tint = mix(
                vec3(0.44, 0.56, 0.66),
                vec3(0.80, 0.88, 0.95),
                clamp(crack * 0.85 + rim_frost * 0.60 + (vor.y - 0.5) * 0.16, 0.0, 1.0),
            );
            let frosty_rough = mix(0.26, 0.42, clamp(crack * 0.65 + rim_frost * 0.50 + crystal_grain * 0.45, 0.0, 1.0));
            let ice_rough = mix(frosty_rough, 0.11, thaw_open * 0.65);
            out.base = mix(out.base, ice_tint, blend_ice * 0.82);
            out.roughness = mix(out.roughness, ice_rough, blend_ice);
            let micro_n = vec2(
                rain_noise(at.xz * 20.0) - 0.5,
                rain_noise(at.zx * 20.0 + 9.0) - 0.5,
            ) * (0.10 + 0.18 * crack) * detail_fade;
            out.normal = normalize(mix(out.normal, normalize(vec3(micro_n.x, 1.0, micro_n.y)), blend_ice));
            out.ice = blend_ice;
        }
        // Crisp crystalline hoarfrost rim on cold exposed stone, wood, and ground (melts away above 0 C).
        let frost_drive = max(smoothstep(0.05, 0.75, ice_cover) * 0.82, cold * wet * 0.55) * (1.0 - thaw_open * 0.92);
        let frost_strength = exposed_up * smoothstep(0.28, 0.85, facing.y) * frost_drive;
        if frost_strength > 0.02 && snow_cover < 0.82 {
            let crystal = rain_noise(at.xz * 13.5 + at.y * 5.0);
            let cluster = rain_noise(at.xz * 2.6 + at.y * 1.5);
            let puddle_rim = smoothstep(0.0, 0.08, pool) * (1.0 - smoothstep(0.08, 0.38, pool));
            let frost = frost_strength
                * clamp(smoothstep(0.32, 0.82, 0.55 * crystal + 0.45 * cluster) + puddle_rim * 0.65, 0.0, 1.0)
                * (1.0 - pool * 0.85);
            out.base = mix(out.base, vec3(0.78, 0.85, 0.93), frost * 0.62);
            out.roughness = mix(out.roughness, 0.38, frost * 0.60);
            out.ice = max(out.ice, frost * 0.65);
        }
    }

    // 4. Snow accumulation: shelter-masked, steep-cliff shedding, windward drifts & sastrugi ripples, slushy melt.
    if snow_cover > 0.005 && exposed_up > 0.005 {
        let wind_dir = weather_wind_dir();
        let wind_perp = vec2(-wind_dir.y, wind_dir.x);
        let along = dot(at.xz, wind_dir);
        let across = dot(at.xz, wind_perp);
        let wind_speed = length(shadows.weather_wind.xy);
        let wind_sculpt = clamp(wind_speed / 12.0, 0.0, 1.0);
        // Slow micro-creep along wind travel for surface sastrugi ripples while macro drifts stay anchored.
        let travel_along = dot(shadows.weather_wind.zw, wind_dir) * 0.008;

        // Wind-aligned macro drift mounds & sculpted sastrugi ripples.
        let drift_macro = rain_noise(vec2(along * 0.09, across * 0.24) + vec2(3.1, 7.4));
        let ripple_phase = vec2(along * 0.42 - travel_along, across * 1.45)
            + vec2(drift_macro * 1.35, -drift_macro * 0.75);
        let sastrugi = rain_noise(ripple_phase);
        let fine_ripple = rain_noise(ripple_phase * 2.4 + vec2(11.3, 5.7));
        let fine_pack = rain_noise(at.xz * 3.4 + at.y * 2.1);

        // Steep faces (facing.y < 0.45) shed snow naturally so cliff rock & stone faces poke out dramatically.
        let upward = smoothstep(0.45, 0.80, facing.y);
        // Windward faces (facing into incoming wind, i.e. -dot(facing.xz, wind_dir) > 0) and hollows bank deeper.
        let windward = -dot(facing.xz, wind_dir) * (0.30 * wind_sculpt);
        let hollow_drift = clamp(7.0 * reach.hollow, -0.18, 0.45);
        let drift_height = 0.50 * drift_macro + 0.32 * sastrugi + 0.18 * fine_pack + windward + hollow_drift;

        // Crisp sheltered edge around roofs and eaves; warm melt recedes snow into patchy slush.
        let snow_open = smoothstep(0.10, 0.76, exposed);
        let melt_patch = melt * (0.14 + 0.16 * (1.0 - drift_macro));
        let threshold = mix(0.92, -0.18, snow_cover) + melt_patch;
        let snow_depth = snow_open * upward * smoothstep(threshold - 0.16, threshold + 0.20, drift_height);

        if snow_depth > 0.005 {
            // Active melt turns receding snow margins and thawed patches into dark-grey glossy wet slush.
            let melt_active = smoothstep(0.05, 0.35, melt);
            let margin = 1.0 - smoothstep(0.20, 0.85, snow_depth);
            let slush = melt_active * clamp(0.32 + 0.68 * margin, 0.0, 1.0);
            let crest = smoothstep(0.25, 0.80, 0.65 * sastrugi + 0.35 * drift_macro);
            let fresh_snow = mix(vec3(0.80, 0.85, 0.93), vec3(0.87, 0.90, 0.95), crest);
            let slush_col = vec3(0.30, 0.35, 0.41);
            let snow_col = mix(fresh_snow, slush_col, slush * 0.78);

            // Soften underlying bumpy normals under pillowy snow and add wind-carved sastrugi micro-normals.
            let d_eps = 0.18;
            let r_dx = rain_noise(ripple_phase + vec2(d_eps * 0.42, 0.0)) - sastrugi;
            let r_dz = rain_noise(ripple_phase + vec2(0.0, d_eps * 1.45)) - sastrugi;
            let f_dx = rain_noise((ripple_phase + vec2(d_eps * 0.42, 0.0)) * 2.4 + vec2(11.3, 5.7)) - fine_ripple;
            let f_dz = rain_noise((ripple_phase + vec2(0.0, d_eps * 1.45)) * 2.4 + vec2(11.3, 5.7)) - fine_ripple;
            let g_along = r_dx * 1.2 + f_dx * 0.45;
            let g_across = r_dz * 1.4 + f_dz * 0.50;
            let ripple_amp = (0.18 + 0.30 * wind_sculpt) * snow_depth
                * (1.0 - smoothstep(0.05, 0.32, footprint));
            let wind_n = vec3(
                wind_dir.x * g_along + wind_perp.x * g_across,
                0.0,
                wind_dir.y * g_along + wind_perp.y * g_across,
            ) * (-ripple_amp);
            let pillow_n = normalize(mix(out.normal, facing, 0.78 * snow_depth) + wind_n);

            out.base = mix(out.base, snow_col, snow_depth);
            out.metalness = mix(out.metalness, 0.0, snow_depth);
            out.roughness = mix(out.roughness, mix(0.64, 0.18, slush), snow_depth);
            out.normal = normalize(mix(out.normal, pillow_n, snow_depth));
            out.snow = snow_depth * (1.0 - 0.85 * slush);
        }
    }

    return out;
}
