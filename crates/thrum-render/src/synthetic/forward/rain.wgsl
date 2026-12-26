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

    if wet <= 0.0 && falling <= 0.0 && snow_cover <= 0.0 && ice_cover <= 0.0 && dust <= 0.0 {
        return out;
    }

    let faces_precip = smoothstep(-0.2, 0.4, dot(facing, shadows.rain_from.xyz));
    // Splashes, wind eddies, and drift feathering leave no ruler-straight edge under a roof.
    let fray = vec2(rain_noise(at.xz * 2.3), rain_noise(at.zx * 2.3 + 31.0)) - 0.5;
    let reach = rain_reach(at + vec3(fray.x, 0.0, fray.y) * (0.55 * max(facing.y, 0.0)), facing);
    let exposed = reach.open;
    let caught = exposed * faces_precip;
    let footprint = sqrt(max(length(dx) * length(dy), 1e-8));

    var pattern = 0.5;
    if reach.stands {
        pattern = 0.65 * rain_noise(at.xz * 0.45 + 0.3 * at.y)
            + 0.35 * rain_noise(at.zx * 1.7 + at.y);
    }

    // 1. Dry wind-blown sand / dust settling lightly in flat crevices during dust storms.
    if dust > 0.15 && wet < 0.25 && snow_cover < 0.1 && exposed > 0.01 {
        let flat = smoothstep(0.55, 0.92, facing.y);
        let wind_dir = weather_wind_dir();
        let wind_perp = vec2(-wind_dir.y, wind_dir.x);
        let along = dot(at.xz, wind_dir);
        let across = dot(at.xz, wind_perp);
        let streak = rain_noise(vec2(along * 0.22, across * 1.15));
        let dust_mask = exposed * flat * smoothstep(0.15, 0.95, dust) * (0.22 + 0.30 * streak) * (1.0 - wet * 3.0);
        let sand_albedo = vec3(0.42, 0.30, 0.17);
        out.base = mix(out.base, sand_albedo, dust_mask * 0.55);
        out.roughness = mix(out.roughness, max(out.roughness, 0.82), dust_mask * 0.5);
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

        // Overland runoff rivulets streaming downhill on sloped rocks, roofs, and walls.
        let sloped = smoothstep(0.20, 0.42, facing.y) * (1.0 - smoothstep(0.88, 0.97, facing.y));
        let runoff_drive = max(falling, max(0.0, eff_wet - 0.42) * 1.4) * (1.0 - smoothstep(0.15, 0.6, ice_cover));
        if sloped > 0.01 && runoff_drive > 0.02 && detail >= 1.0 {
            let down_raw = vec3(0.0, -1.0, 0.0) - facing * (-facing.y);
            let down_len = length(down_raw);
            if down_len > 0.05 {
                let down = down_raw / down_len;
                let across = normalize(cross(facing, down));
                let s_along = dot(at, down);
                let s_across = dot(at, across);
                let wobble = 0.22 * sin(s_along * 3.1 + rain_noise(vec2(s_across * 2.5, s_along * 0.8)) * 5.0);
                let speed = (0.65 + 1.35 * down_len) * (0.45 + 0.85 * runoff_drive);
                let ch1 = rain_noise(vec2((s_across + wobble) * 5.5, s_along * 1.15 - clock * speed));
                let ch2 = rain_noise(vec2((s_across - wobble * 0.6) * 11.0 + 13.0, s_along * 2.2 - clock * speed * 1.35));
                let rivulet = caught * sloped * runoff_drive
                    * smoothstep(0.56, 0.80, 0.65 * ch1 + 0.35 * ch2)
                    * (1.0 - smoothstep(0.03, 0.16, footprint));
                if rivulet > 0.01 {
                    let ridge = (ch2 - 0.5) * 0.28 * rivulet;
                    out.base = mix(out.base, 0.72 * soaked, rivulet * 0.5);
                    out.roughness = mix(out.roughness, 0.055, rivulet * 0.88);
                    out.normal = normalize(out.normal + across * ridge);
                }
            }
        }

        // Standing puddles in level or hollow ground.
        let level = smoothstep(0.968, 0.994, facing.y);
        if reach.stands && level > 0.0 {
            let stood = mix(-0.15, 0.44, smoothstep(0.28, 1.0, eff_wet))
                + clamp(9.0 * reach.hollow, -0.4, 0.52);
            pool = caught * level * smoothstep(0.0, 0.055, stood - pattern);
            if pool > 0.0 {
                let rings = rain_rings(at.xz, footprint);
                out.base = mix(out.base, 0.55 * soaked, pool);
                out.roughness = mix(out.roughness, min(out.roughness, 0.035 + rings.z), pool);
                out.normal = normalize(mix(out.normal, normalize(vec3(-rings.x, 1.0, -rings.y)), pool));
            }
        }
    }

    // 3. Puddle freezing & cold surface hoarfrost / rime glaze.
    if ice_cover > 0.01 || (temp < 1.0 && wet > 0.05) {
        let cold = clamp((1.0 - temp) / 6.0, 0.0, 1.0);
        // Frozen puddles freeze from shallow rims inward with crystalline fractures.
        if pool > 0.01 && ice_cover > 0.01 {
            let rim_bias = (1.0 - pool) * 0.26;
            let puddle_ice = smoothstep(0.06, 0.58, ice_cover + rim_bias);
            let vor = weather_voronoi(at.xz * 3.8 + vec2(pattern * 0.4));
            let crack = (1.0 - smoothstep(0.0, 0.055, vor.x)) * (1.0 - smoothstep(0.04, 0.22, footprint));
            let rim_frost = smoothstep(0.0, 0.35, puddle_ice) * (1.0 - smoothstep(0.35, 0.85, puddle_ice));
            let melt_sheen = melt * smoothstep(0.15, 0.85, pattern);
            let ice_tint = mix(vec3(0.18, 0.26, 0.34), vec3(0.68, 0.78, 0.88), clamp(crack * 0.75 + rim_frost * 0.55, 0.0, 1.0));
            let blend_ice = pool * puddle_ice * (1.0 - 0.55 * melt_sheen);
            out.base = mix(out.base, ice_tint, blend_ice * 0.72);
            out.roughness = mix(out.roughness, mix(0.09, 0.34, clamp(crack + rim_frost * 0.6, 0.0, 1.0)), blend_ice);
            let micro = vec2(rain_noise(at.xz * 18.0) - 0.5, rain_noise(at.zx * 18.0 + 9.0) - 0.5) * 0.07;
            out.normal = normalize(mix(out.normal, normalize(vec3(micro.x, 1.0, micro.y)), blend_ice));
            out.ice = blend_ice;
        }
        // Subtle hoarfrost on exposed cold surfaces (grass/stone/wood rims).
        let frost_strength = exposed * smoothstep(0.35, 0.9, facing.y) * max(ice_cover * 0.65, cold * wet * 0.6) * (1.0 - melt * 0.8);
        if frost_strength > 0.02 && snow_cover < 0.85 {
            let crystal = rain_noise(at.xz * 9.5 + at.y * 4.0);
            let frost = frost_strength * smoothstep(0.35, 0.85, crystal) * (1.0 - pool);
            out.base = mix(out.base, vec3(0.76, 0.83, 0.90), frost * 0.52);
            out.roughness = mix(out.roughness, 0.38, frost * 0.5);
            out.ice = max(out.ice, frost * 0.5);
        }
    }

    // 4. Snow accumulation: shelter-masked, slope-shedding, wind-sculpted drifts & sastrugi ridges, slushy melt.
    if snow_cover > 0.005 && exposed > 0.005 {
        let wind_dir = weather_wind_dir();
        let wind_perp = vec2(-wind_dir.y, wind_dir.x);
        let along = dot(at.xz, wind_dir);
        let across = dot(at.xz, wind_perp);
        let wind_speed = length(shadows.weather_wind.xy);
        let wind_sculpt = clamp(wind_speed / 12.0, 0.0, 1.0);

        // Wind-aligned macro drift mounds & elongated sastrugi ridges.
        let drift_macro = rain_noise(vec2(along * 0.09, across * 0.24) + vec2(3.1, 7.4));
        let sastrugi = rain_noise(vec2(along * 0.38, across * 1.25) + vec2(drift_macro * 1.4, -drift_macro * 0.8));
        let fine_pack = rain_noise(at.xz * 3.4 + at.y * 2.1);

        // Upward surfaces catch snow; cliffs shed it. Leeward slopes and hollows drift deeper.
        let upward = smoothstep(0.36, 0.84, facing.y);
        let leeward = -dot(facing.xz, wind_dir) * (0.28 * wind_sculpt);
        let hollow_drift = clamp(6.0 * reach.hollow, -0.22, 0.42);
        let drift_height = 0.52 * drift_macro + 0.30 * sastrugi + 0.18 * fine_pack + leeward + hollow_drift;

        // Progressive threshold: thin snow collects in hollows & leeward crevices first, then blankets all.
        let melt_patch = melt * (0.35 + 0.30 * (1.0 - drift_macro));
        let threshold = mix(0.92, -0.18, snow_cover) + melt_patch;
        let snow_depth = exposed * upward * smoothstep(threshold - 0.16, threshold + 0.22, drift_height);

        if snow_depth > 0.005 {
            // Active melt leaves a wet dark slush collar at receding snow margins.
            let slush = melt * snow_depth * (1.0 - smoothstep(0.18, 0.65, snow_depth));
            let fresh_snow = vec3(0.84, 0.88, 0.94);
            let slush_col = vec3(0.36, 0.42, 0.49);
            let snow_col = mix(fresh_snow, slush_col, slush * 0.72);

            // Soften underlying bumpy normals under thick snow and add wind-carved sastrugi ripple normals.
            let d_eps = 0.22;
            let s_dx = rain_noise(vec2((along + d_eps) * 0.38, across * 1.25) + vec2(drift_macro * 1.4, -drift_macro * 0.8)) - sastrugi;
            let s_dz = rain_noise(vec2(along * 0.38, (across + d_eps) * 1.25) + vec2(drift_macro * 1.4, -drift_macro * 0.8)) - sastrugi;
            let ripple_amp = (0.14 + 0.24 * wind_sculpt) * snow_depth * (1.0 - smoothstep(0.06, 0.35, footprint));
            let wind_n = vec3(wind_dir.x * s_dx + wind_perp.x * s_dz, 0.0, wind_dir.y * s_dx + wind_perp.y * s_dz) * (-ripple_amp);
            let pillow_n = normalize(mix(out.normal, facing, 0.75 * snow_depth) + wind_n);

            out.base = mix(out.base, snow_col, snow_depth);
            out.metalness = mix(out.metalness, 0.0, snow_depth);
            out.roughness = mix(out.roughness, mix(0.62, 0.26, slush), snow_depth);
            out.normal = normalize(mix(out.normal, pillow_n, snow_depth));
            out.snow = snow_depth * (1.0 - 0.7 * slush);
        }
    }

    return out;
}
