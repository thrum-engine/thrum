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

// Bilinearly sampled rain height probe relative to `here` (in metres), with validity dropping
// cleanly to zero across sharp single-texel drop-offs (pier edges, pilings, plank gaps, curbs).
fn rain_probe(pos: vec2<f32>, here: f32, inv_span: f32) -> vec2<f32> {
    let lo = floor(pos);
    let f = pos - lo;
    let c = vec2<i32>(lo);
    let d00 = rain_depth(c);
    let d10 = rain_depth(c + vec2(1, 0));
    let d01 = rain_depth(c + vec2(0, 1));
    let d11 = rain_depth(c + vec2(1, 1));
    let local_step = (max(max(d00, d10), max(d01, d11)) - min(min(d00, d10), min(d01, d11))) / inv_span;
    let d = mix(mix(d00, d10, f.x), mix(d01, d11, f.x), f.y);
    let delta = (d - here) / inv_span;
    let valid = (1.0 - smoothstep(0.04, 0.11, local_step))
        * (1.0 - smoothstep(0.08, 0.15, abs(delta)));
    return vec2(delta, valid);
}

fn rain_reach_ex(at: vec3<f32>, facing: vec3<f32>, need_hollow: bool) -> RainReach {
    let metrics = shadows.rain_metrics;
    let range = distance(at, shadows.eye.xyz);
    if metrics.x <= 0.0 || range >= metrics.x { return RainReach(1.0, true, 0.0); }
    let lifted = at + 2.0 * metrics.y * facing;
    let p = (shadows.rain_view_proj * vec4(lifted, 1.0)).xyz;
    let centre = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE) - 0.5;
    let far = smoothstep(0.75 * metrics.x, metrics.x, range);
    // On Low tier, use a single depth fetch and always skip hollow probes (9x fewer fetches).
    if shadows.weather_surface.w < 0.5 {
        let depth = rain_depth(vec2<i32>(floor(centre + 0.5)));
        let open = f32(depth <= p.z + metrics.w);
        let stands = abs(depth - p.z) < 4.0 * metrics.y * metrics.z;
        return RainReach(mix(open, 1.0, far), stands, 0.0);
    }
    let first = floor(centre);
    let part = centre - first;
    var open = 0.0;
    var nearest = 1.0;
    var here_smooth = 0.0;
    var min_d = 1.0;
    var max_d = 0.0;
    for (var corner = 0u; corner < 4u; corner++) {
        let offset = vec2(f32(corner & 1u), f32(corner >> 1u));
        let depth = rain_depth(vec2<i32>(first + offset));
        let weight = mix(1.0 - part, part, offset);
        let w = weight.x * weight.y;
        open += w * f32(depth <= p.z + metrics.w);
        nearest = min(nearest, abs(depth - p.z));
        here_smooth += w * depth;
        min_d = min(min_d, depth);
        max_d = max(max_d, depth);
    }
    var hollow = 0.0;
    let stands = nearest < 4.0 * metrics.y * metrics.z;
    let local_flat = 1.0 - smoothstep(0.04, 0.11, (max_d - min_d) / metrics.z);
    if need_hollow && stands && facing.y > 0.82 && local_flat > 0.01 {
        // Bilinear opposite probes smooth out heightmap texel boundaries and reject step drop-offs
        // (> 0.15 m) so pier edges, pilings, and terrace curbs never create blocky frost or puddles.
        let step_f = f32(RAIN_HOLLOW);
        for (var way = 0u; way < 2u; way++) {
            let step = select(vec2(step_f, 0.0), vec2(0.0, step_f), way == 1u);
            let p_pos = rain_probe(centre + step, here_smooth, metrics.z);
            let p_neg = rain_probe(centre - step, here_smooth, metrics.z);
            let valid = p_pos.y * p_neg.y * local_flat;
            hollow += 0.25 * (p_pos.x + p_neg.x) * valid;
        }
    }
    return RainReach(mix(open, 1.0, far), stands, hollow * (1.0 - far));
}

fn rain_reach(at: vec3<f32>, facing: vec3<f32>) -> RainReach {
    return rain_reach_ex(at, facing, false);
}

// Organic standing-puddle raindrop ripples: two rotated, prime-scaled jittered grids (1.0x and
// 1.47x rotated 37 deg) with wide per-cell center jitter (0.16..0.84), sparse drop spawning, and
// crisp concentric ring crests that shimmer in glossy reflections without darkening into charcoal rings.
fn puddle_rain_rings(at: vec2<f32>, footprint: f32, detail: f32) -> vec3<f32> {
    let falling = shadows.rain_state.y * (1.0 - smoothstep(0.12, 0.55, shadows.weather_surface.y));
    if falling <= 0.0 { return vec3(0.0); }
    let width = 0.018;
    let seen = 1.0 - smoothstep(0.55, 2.8, footprint / width);
    // Tiny roughness micro-bump when ripples shrink below pixel size (never dulls mirror water dark).
    let unseen = 0.020 * sqrt(falling) * (1.0 - seen);
    var slope = vec2(0.0);
    if seen > 0.0 {
        let layers = select(1u, 2u, detail >= 0.5);
        let spawn_prob = 0.18 + 0.58 * sqrt(falling);
        for (var layer = 0u; layer < layers; layer++) {
            let cell_size = select(0.50, 0.50 * 1.47, layer == 1u);
            let angle = select(0.21, 0.21 + 0.64577, layer == 1u);
            let offset_uv = select(vec2(3.7, 9.1), vec2(19.3, -11.7), layer == 1u);
            let across = vec2(cos(angle), sin(angle));
            let along = vec2(-across.y, across.x);
            let turned = vec2(dot(at, across), dot(at, along)) / cell_size + offset_uv;
            let cell = vec2<i32>(floor(turned));
            let cell_h = rain_random(cell, 13u + 7u * layer);
            let life = 0.55 + 0.35 * cell_h.y;
            let clock = shadows.rain_state.z / life + cell_h.x;
            let turn = u32(max(floor(clock), 0.0));
            let drop = rain_random(cell, 29u + layer * 17u + turn * 11u);
            if drop.z > spawn_prob { continue; }
            let size_h = rain_random(cell, 53u + layer * 19u + turn * 7u);
            let age = fract(clock);
            let centre = 0.16 + 0.68 * drop.xy;
            let edge_m = min(min(centre.x, 1.0 - centre.x), min(centre.y, 1.0 - centre.y)) * cell_size;
            let max_r = clamp(0.08 + 0.11 * size_h.x, 0.06, max(edge_m - 0.030, 0.06));
            let away = (turned - vec2<f32>(cell) - centre) * cell_size;
            let dist = max(length(away), 1e-4);
            let radius = age * max_r;
            let x = (dist - radius) / width;
            let env = exp(-0.52 * x * x) * smoothstep(0.0, 0.08, age) * (1.0 - age) * (1.0 - 0.65 * age);
            let wave = sin(2.45 * x) * env;
            let way = away / dist;
            slope += (way.x * across + way.y * along) * (wave * 0.68);
        }
        let sl = length(slope);
        if sl > 0.42 { slope *= 0.42 / sl; }
    }
    return vec3(slope * seen, unseen);
}

struct RainWetted {
    base: vec3<f32>,
    metalness: f32,
    roughness: f32,
    normal: vec3<f32>,
    snow: f32,
    ice: f32,
    fresnel_scale: f32,
}

fn weather_wind_dir() -> vec2<f32> {
    let w = shadows.weather_wind.xy;
    let len = length(w);
    return select(vec2(1.0, 0.0), w / max(len, 1e-4), len > 0.05);
}

fn rain_wetted(at: vec3<f32>, facing: vec3<f32>, base: vec3<f32>, metalness: f32, roughness: f32,
               normal: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> RainWetted {
    var out = RainWetted(base, metalness, roughness, normal, 0.0, 0.0, 1.0);
    let wet = shadows.rain_state.x;
    let falling = shadows.rain_state.y;
    let clock = shadows.rain_state.z;
    let temp = shadows.rain_state.w;
    let snow_cover = shadows.weather_surface.x;
    let ice_cover = shadows.weather_surface.y;
    let melt = shadows.weather_surface.z;
    let detail = shadows.weather_surface.w;
    let dust = shadows.rain_from.w;

    // Ceilings, eaves, soffits, beam bottoms, and lower undersides stay 100% dry, bare, and matte.
    if facing.y <= 0.02 || (wet <= 0.0 && falling <= 0.0 && snow_cover <= 0.0 && ice_cover <= 0.0 && dust <= 0.0) {
        return out;
    }

    // Separate upward surfaces from near-vertical windward faces:
    // - Upward faces (facing.y >= 0.05) receive top rain, puddles, runoff, frost, snow, and dust.
    // - Steeply pitched windward faces (0.02 < facing.y < 0.05) only get wind-driven rain dampness/streaks,
    //   never ceilings or downward overhangs.
    let wall_ok = smoothstep(0.02, 0.05, facing.y);
    let top_up = smoothstep(0.05, 0.28, facing.y);
    let windward_wall = wall_ok * (1.0 - top_up)
        * smoothstep(0.02, 0.30, max(dot(facing.xz, shadows.rain_from.xz), 0.0));
    let top_catch = top_up * smoothstep(-0.05, 0.35, dot(facing, shadows.rain_from.xyz));
    let faces_precip = clamp(top_catch + windward_wall * 0.78, 0.0, 1.0);

    // Meadow turf (`surface_sheen < 1` under standing grass), green foliage canopies, and permeable
    // sandy/earthy soils (`roughness >= 0.84` with warm chroma) absorb water and stay firmly matte
    // without forming mirror puddles, glossy sheet-flow rivulets, or plastic specular hotspots.
    // Under snowpack, terrain shading attenuates `surface.grown` by up to 85% (shrinking
    // `1 - surface_sheen` down to ~0.15 while solid meshes remain 0.0) and cools turf toward pale
    // frost (`winter_soil`), so recover full turf/soil detection before gating puddles and slush.
    let turf_raw = clamp(1.0 - surface_sheen, 0.0, 1.0);
    let turf = clamp(turf_raw / mix(1.0, 0.14, smoothstep(0.05, 0.45, snow_cover)), 0.0, 1.0);
    let base_luma = dot(base, vec3(0.2126, 0.7152, 0.0722));
    let winter_soil = smoothstep(0.02, 0.15, max(snow_cover, ice_cover))
        * smoothstep(0.86, 0.91, roughness) * (1.0 - metalness)
        * smoothstep(0.14, 0.24, base_luma)
        * smoothstep(0.98, 1.06, base.b / max(base.r, 0.01));
    let green_ratio = smoothstep(1.12, 1.32, base.g / max(max(base.r, base.b), 0.01));
    let green_veg = max(turf, smoothstep(0.68, 0.74, roughness) * (1.0 - metalness) * green_ratio);
    let foliage_canopy = smoothstep(0.74, 0.82, roughness) * (1.0 - metalness) * green_ratio;
    let warm_chroma = smoothstep(1.50, 1.80, base.r / max(base.b, 0.01));
    let permeable_soil = max(max(turf, winter_soil), smoothstep(0.81, 0.85, roughness) * (1.0 - metalness) * warm_chroma);
    let permeable_ground = max(max(turf, winter_soil), smoothstep(0.87, 0.91, roughness) * (1.0 - metalness) * warm_chroma);
    let hard_surface = (1.0 - smoothstep(0.82, 0.905, roughness))
        * (1.0 - max(foliage_canopy, permeable_ground));
    // Warm-brown slotted wood planks (piers, barrel tops) drain through seams and grain rather than
    // holding flat silver mirror stickers, while neutral/cool stone and slate keep full puddles.
    let wood_plank = smoothstep(1.65, 2.35, base.r / max(base.b, 0.01))
        * smoothstep(1.22, 1.55, base.r / max(base.g, 0.01))
        * (1.0 - smoothstep(0.75, 0.84, roughness))
        * (1.0 - metalness)
        * (1.0 - max(foliage_canopy, permeable_ground));

    // Gentle low-frequency border feathering scaled by upwardness avoids harsh texel zig-zags
    // along terrace steps and shed eaves without smearing rain under roofs. Active thaw widens
    // border feathering slightly so receding snow never leaves straight lines along stone seams.
    let melt_active = smoothstep(0.04, 0.34, melt);
    let fray_amp = (mix(0.32, 0.14, snow_cover) + 0.20 * melt_active)
        * smoothstep(0.35, 0.95, facing.y);
    var fray_offset = vec3(0.0);
    if detail >= 0.5 && fray_amp > 0.005
        && shadows.rain_metrics.x > 0.0
        && distance(at, shadows.eye.xyz) < shadows.rain_metrics.x + 0.6
    {
        let fray = vec2(rain_noise(at.xz * 1.15), rain_noise(at.zx * 1.15 + 31.0)) - 0.5;
        fray_offset = vec3(fray.x, 0.0, fray.y) * fray_amp;
    }
    let eff_wet_raw = max(wet, melt * 0.85);
    let need_hollow = (eff_wet_raw > 0.20 && facing.y > 0.993 && max(foliage_canopy, permeable_ground) < 0.99)
        || (snow_cover > 0.10 && detail >= 2.5 && facing.y > 0.82);
    let reach = rain_reach_ex(at + fray_offset, facing, need_hollow);
    let exposed = reach.open;
    let exposed_up = exposed * top_up;
    let caught = exposed * faces_precip;
    let footprint = sqrt(max(length(dx) * length(dy), 1e-8));
    let thaw_open = smoothstep(0.04, 0.38, melt);

    var pattern = 0.5;
    if reach.stands && (wet > 0.0 || melt > 0.0) && caught > 0.004
        && !(snow_cover >= 0.78 && melt < 0.05)
    {
        let p_rot = vec2(at.x * 0.80 - at.z * 0.60, at.x * 0.60 + at.z * 0.80);
        if detail < 0.5 {
            // Low tier: 2 fast rotated octaves (skipping 2 domain-warp calls + fine octave).
            let n_macro = rain_noise(p_rot * 0.38 + vec2(1.4, 2.9));
            let n_mid = rain_noise(
                vec2(p_rot.x * 0.72 + p_rot.y * 0.69, -p_rot.x * 0.69 + p_rot.y * 0.72) * 1.18 + vec2(7.3, 4.1)
            );
            pattern = 0.62 * n_macro + 0.38 * n_mid;
        } else {
            // Rotated, domain-warped multi-octave noise breaks up world-axis alignment for organic shorelines.
            let warp = vec2(
                rain_noise(p_rot * 0.52 + vec2(3.7, 9.1) + 0.25 * at.y) - 0.5,
                rain_noise(p_rot.yx * 0.52 + vec2(14.3, 5.8) - 0.25 * at.y) - 0.5,
            );
            let pw = p_rot + warp * 1.35;
            let n_macro = rain_noise(pw * 0.38 + vec2(1.4, 2.9));
            let n_mid = rain_noise(
                vec2(pw.x * 0.72 + pw.y * 0.69, -pw.x * 0.69 + pw.y * 0.72) * 1.18 + vec2(7.3, 4.1)
            );
            var n_fine = 0.5;
            if footprint <= 0.18 {
                n_fine = rain_noise(pw * 3.1 + vec2(19.2, 11.6));
            }
            pattern = 0.52 * n_macro + 0.32 * n_mid + 0.16 * n_fine;
        }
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
    var soaked = out.base;
    if (wet > 0.0 || melt > 0.0) && caught > 0.004 {
        let eff_wet = clamp(eff_wet_raw, 0.0, 1.0);
        let pores = caught * smoothstep(0.0, 0.45, 1.25 * eff_wet - 0.3 * pattern);
        // Sub-zero air freezes surface moisture into matte rime rather than a glossy liquid water film.
        let liquid_share = 1.0 - smoothstep(-0.5, -3.5, temp) * (1.0 - thaw_open);
        let film = caught * smoothstep(0.18, 0.92, 1.22 * eff_wet - 0.38 * pattern)
            * mix(0.20, 1.0, liquid_share);
        let porous = clamp((roughness - 0.28) / 0.45, 0.0, 1.0) * (1.0 - metalness);
        // Water in pores traps light via total internal reflection, darkening porous soils/stone/wood/cloth.
        soaked = 0.98 * 0.40 * out.base / max(vec3(0.01), vec3(1.0) - 0.60 * out.base);
        out.base = mix(out.base, soaked, pores * porous);
        // Keep non-puddled damp timber and porous stone in a genuinely textured damp-matte band
        // (0.46..0.76 across smooth wood..rough hewn stone) independent of `melt` so direct low
        // sun never blows wet stone patios into a flat #FFFFFF glare slab once snow finishes
        // melting, while dark wet pores give rich wet contrast against crisp mirror puddles.
        let metal_smooth = max(metalness, 1.0 - smoothstep(0.32, 0.46, roughness));
        let ultra_matte = smoothstep(0.885, 0.935, roughness) * (1.0 - metalness);
        let smooth_wet_rough = min(out.roughness, 0.06 + 0.16 * out.roughness);
        let damp_lo = mix(0.48, 0.58, melt_active);
        let damp_hi = mix(0.78, 0.82, melt_active);
        let damp_sheen_rough = mix(damp_lo, damp_hi, clamp((roughness - 0.45) / 0.43, 0.0, 1.0));
        let matte_wet_rough = mix(max(0.78, damp_hi), 0.84, smoothstep(0.90, 0.96, roughness));
        var film_rough = mix(damp_sheen_rough, smooth_wet_rough, metal_smooth);
        film_rough = mix(film_rough, matte_wet_rough, ultra_matte);
        let soil_matte_floor = 0.74;
        let matte_floor = max(
            max(soil_matte_floor * green_veg, soil_matte_floor * permeable_soil),
            0.76 * foliage_canopy,
        );
        film_rough = min(out.roughness, max(film_rough, matte_floor));
        // Swollen wet timber grain stays textured damp-matte (~0.72) rather than catching grazing glare.
        let wet_wood_rough = mix(film_rough, max(film_rough, 0.72), wood_plank);
        out.roughness = mix(out.roughness, wet_wood_rough, film);
        // Micro-cavity self-occlusion on rough wet dielectrics (slate roofs, porous stone, timber)
        // damps the unattenuated mirror Schlick grazing spike under low backlit direct sun.
        let rough_fres_damp = mix(1.0, 0.06, smoothstep(0.42, 0.76, out.roughness));
        out.fresnel_scale = mix(out.fresnel_scale, rough_fres_damp, max(pores, film) * (1.0 - metalness));
        // Keep normal flattening gentle on porous stone/wood (0.08) so individual stone bevels
        // and mortar joints break up grazing low sun instead of turning patios into glare sheets.
        let norm_flat = mix(0.08, 0.38, metal_smooth)
            * (1.0 - 0.75 * max(ultra_matte, max(foliage_canopy, permeable_soil)))
            * (1.0 - 0.45 * melt_active * (1.0 - metal_smooth));
        out.normal = normalize(mix(out.normal, facing, norm_flat * film));

        // Wind-driven vertical rain streaks on exposed windward walls (never on ceilings/undersides).
        if windward_wall > 0.05 && falling > 0.05 && detail >= 1.0 {
            let wall_across = dot(at.xz, vec2(-facing.z, facing.x));
            let w_streak = rain_noise(vec2(wall_across * 6.5, at.y * 1.15 + clock * 1.6));
            let drip = exposed * windward_wall * falling
                * smoothstep(0.58, 0.84, w_streak)
                * (1.0 - smoothstep(0.03, 0.18, footprint));
            if drip > 0.01 {
                out.base = mix(out.base, 0.76 * soaked, drip * 0.45);
                out.roughness = mix(out.roughness, 0.10, drip * 0.72);
            }
        }

        // Overland runoff rivulets streaming downhill on sloped stone ramps, rocks, and pitched slabs.
        // Covers 10..44 deg slopes cleanly (facing.y ~ 0.72..0.985), giving glistening braided streams
        // racing down 16..19 deg stone ramps without glazing foliage, grass, cloth, or loose sand.
        let sloped = smoothstep(0.62, 0.74, facing.y) * (1.0 - smoothstep(0.980, 0.990, facing.y));
        let loose_sand = smoothstep(0.895, 0.918, roughness) * (1.0 - metalness)
            * smoothstep(1.35, 1.65, base.r / max(base.b, 0.01));
        let runoff_surface = (1.0 - smoothstep(0.905, 0.938, roughness))
            * (1.0 - loose_sand) * (1.0 - max(max(foliage_canopy, green_veg), permeable_soil));
        let runoff_drive = clamp(max(falling * 1.15, max(0.0, eff_wet - 0.30) * 1.45), 0.0, 1.0)
            * (1.0 - smoothstep(0.15, 0.55, ice_cover)) * runoff_surface;
        if sloped > 0.01 && runoff_drive > 0.02 && detail >= 1.0 {
            let down_raw = vec3(0.0, -1.0, 0.0) - facing * (-facing.y);
            let down_len = length(down_raw);
            if down_len > 0.05 {
                let down = down_raw / down_len;
                let across = normalize(cross(facing, down));
                let s_along = dot(at, down);
                let s_across = dot(at, across);
                let warp1 = 0.20 * sin(s_along * 2.1 + rain_noise(vec2(s_across * 1.9, s_along * 0.65)) * 5.2);
                let warp2 = 0.14 * sin(s_along * 3.1 - rain_noise(vec2(s_across * 2.7 + 7.1, s_along * 0.85)) * 4.6);
                let speed = (0.95 + 1.65 * down_len) * (0.55 + 0.85 * runoff_drive);
                let lane1 = (s_across + warp1) * 2.45 + 0.28 * rain_noise(vec2(s_across * 1.5, s_along * 0.40));
                let lane2 = (s_across - warp2) * 4.30 + 0.37 + 0.24 * rain_noise(vec2(s_across * 2.6 + 5.3, s_along * 0.60));
                let d1 = 2.0 * fract(lane1) - 1.0;
                let d2 = 2.0 * fract(lane2) - 1.0;
                let ch1 = smoothstep(0.58, 0.12, abs(d1));
                let ch2 = smoothstep(0.48, 0.08, abs(d2)) * 0.85;
                let surge = 0.62 + 0.38 * rain_noise(vec2((s_across + warp1) * 3.6, s_along * 2.4 - clock * speed * 3.0));
                let rivulet_raw = clamp(max(ch1 * surge, ch2 * (0.55 + 0.45 * surge)), 0.0, 1.0);
                let rivulet = caught * sloped * runoff_drive * rivulet_raw
                    * (1.0 - smoothstep(0.06, 0.32, footprint));
                if rivulet > 0.01 {
                    let meniscus = clamp((d1 * ch1 + 0.68 * d2 * ch2) * 0.85, -0.78, 0.78);
                    let wave_phase = s_along * 16.0 - clock * speed * 11.5
                        + rain_noise(vec2(s_across * 5.0, s_along * 1.8)) * 4.2;
                    let wave_sin = sin(wave_phase);
                    let flow_wave = clamp(wave_sin * 0.40 + (surge - 0.78) * 0.68, -0.68, 0.68);
                    let surge_crest = rivulet * smoothstep(0.45, 0.96, wave_sin) * smoothstep(0.68, 0.96, surge);
                    let horiz_down = normalize(vec3(facing.x, 0.0, facing.z));
                    let flow_dir = normalize(mix(down, horiz_down, 0.35));
                    out.base = mix(out.base, out.base * 0.64, rivulet * 0.90) + vec3(0.035) * surge_crest;
                    out.roughness = mix(out.roughness, 0.025, clamp(rivulet * 1.18, 0.0, 0.98));
                    let stream_n = mix(out.normal, facing, 0.78 * rivulet);
                    out.normal = normalize(stream_n + (across * meniscus + flow_dir * flow_wave) * rivulet);
                }
            }
        }

        // Standing puddles strictly on level impermeable upward-facing ground (< ~6 deg slope so
        // pitched shed roofs shed water cleanly instead of pooling mirror sheets) with feathered
        // organic shorelines and dark porous capillary damp collars.
        let level = smoothstep(0.994, 0.9985, facing.y) * (1.0 - max(foliage_canopy, permeable_ground));
        if reach.stands && level > 0.0 {
            let stood = mix(-0.10, 0.52, smoothstep(0.22, 0.95, eff_wet))
                + clamp(3.6 * reach.hollow, -0.08, 0.20);
            let margin_height = stood - pattern;
            pool = caught * top_up * level * smoothstep(-0.04, 0.20, margin_height);
            if wood_plank > 0.01 && pool > 0.0 {
                let grain_break = rain_noise(at.xz * 7.5 + vec2(3.1, 8.7));
                let plank_drain = smoothstep(0.45, 0.88, grain_break) * 0.22;
                pool *= mix(1.0, plank_drain, wood_plank);
            }
            let damp_collar = caught * top_up * level
                * smoothstep(-0.18, 0.04, margin_height) * (1.0 - pool);
            if damp_collar > 0.005 {
                let collar_rough = mix(
                    mix(0.48, 0.60, melt_active),
                    mix(0.76, 0.82, melt_active),
                    clamp(roughness, 0.0, 1.0),
                );
                out.base = mix(out.base, out.base * 0.78, damp_collar);
                out.roughness = mix(out.roughness, min(out.roughness, collar_rough), damp_collar);
            }
            if pool > 0.0 {
                // Gate raindrop ripples strictly to true standing puddles (pool > 0.20, falling > 0.05)
                // so damp non-puddled stone never shows circular ripple rings.
                var rings = vec3(0.0);
                let ring_gate = smoothstep(0.20, 0.46, pool) * smoothstep(0.05, 0.16, falling);
                if ring_gate > 0.0 && ice_cover < 0.55 {
                    rings = puddle_rain_rings(at.xz, footprint, detail) * ring_gate;
                }
                // Gentle wind-driven capillary micro-ripples break up flat mirror cutouts during
                // calm/thawing weather when raindrop rings are absent.
                var breeze_slope = vec2(0.0);
                let calm_rain = 1.0 - smoothstep(0.04, 0.20, falling);
                let wind_sp = length(shadows.weather_wind.xy);
                let breeze_gate = smoothstep(0.18, 0.45, pool) * calm_rain
                    * smoothstep(0.4, 4.0, wind_sp)
                    * (1.0 - smoothstep(0.04, 0.24, footprint))
                    * (1.0 - smoothstep(0.35, 0.72, ice_cover) * (1.0 - thaw_open));
                if breeze_gate > 0.01 && detail >= 0.5 {
                    let wd = weather_wind_dir();
                    let wp = vec2(-wd.y, wd.x);
                    let wa = dot(at.xz, wd);
                    let wc = dot(at.xz, wp);
                    let p1 = vec2(wa * 9.5 - clock * 2.4, wc * 4.2 + 1.7);
                    let p2 = vec2(wa * 17.0 - clock * 3.8 + 5.3, wc * 9.0 - clock * 0.9);
                    let n1 = rain_noise(p1);
                    let n2 = rain_noise(p2);
                    let gx = (rain_noise(p1 + vec2(0.22, 0.0)) - n1) * 1.15
                           + (rain_noise(p2 + vec2(0.22, 0.0)) - n2) * 0.65;
                    let gz = (rain_noise(p1 + vec2(0.0, 0.22)) - n1) * 0.90
                           + (rain_noise(p2 + vec2(0.0, 0.22)) - n2) * 0.55;
                    let amp = mix(0.08, 0.14, melt_active) * breeze_gate;
                    breeze_slope = (wd * gx + wp * gz) * amp;
                }
                let depth_share = smoothstep(0.25, 0.78, pool);
                // Keep standing water crisp (0.035..0.055) rather than broadening into the 0.11..0.35
                // direct-sun GGX glare peak, with a tight meniscus edge and water-IOR grazing Fresnel
                // damping so backlit thaw puddles reflect rich sky + subtle ripples without whiteouts
                // while side-lit and rain puddles stay unmistakably mirror-glossy.
                let thaw_water_floor = mix(0.035, 0.050, smoothstep(0.10, 0.40, melt));
                let water_edge_rough = mix(0.050, 0.062, melt_active);
                let water_rough = mix(water_edge_rough, thaw_water_floor, depth_share) + min(rings.z, 0.025);
                let water_gloss = smoothstep(0.24, 0.30, pool);
                let water_norm_blend = pool * mix(0.65, mix(0.96, 0.88, melt_active), depth_share);
                let puddle_albedo_scale = mix(0.52, 0.38, melt_active);
                let water_ripple_n = normalize(vec3(-(rings.x + breeze_slope.x), 1.0, -(rings.y + breeze_slope.y)));
                out.base = mix(out.base, puddle_albedo_scale * soaked, pool);
                out.roughness = mix(out.roughness, min(out.roughness, water_rough), water_gloss);
                out.normal = normalize(mix(out.normal, water_ripple_n, water_norm_blend));
                out.fresnel_scale = mix(out.fresnel_scale, 0.08, water_gloss * (1.0 - metalness));
            }
        }
    }

    // 3. Puddle freezing & cold surface hoarfrost / rime glaze (upward surfaces only).
    if exposed_up > 0.005 && (ice_cover > 0.05 || (temp < 1.0 && wet > 0.05)) {
        let cold = clamp((1.0 - temp) / 6.0, 0.0, 1.0);
        // Hard non-porous surfaces (stone, slate, wood, metal, asphalt) hold discrete cracked ice
        // puddles; rough sandy/earthy soils (roughness >= 0.90) freeze softly as matte frosted soil
        // instead of blue Voronoi cracked-ice tiles.
        let crack_thaw_gate = 1.0 - smoothstep(0.06, 0.22, melt);
        if pool > 0.02 && ice_cover > 0.05 {
            // Active warm thaw clears Voronoi cracks completely and melts puddle interiors back
            // into rich dark rippled meltwater without flattening out capillary wavelets.
            let melt_edge = rain_noise(at.xz * 3.6 + vec2(6.1, 2.3));
            let thaw_pool = thaw_open * smoothstep(0.06, 0.34, pool + 0.18 * (melt_edge - 0.5));
            let melt_water = pool * thaw_pool;
            if melt_water > 0.01 {
                let thaw_water_floor = mix(0.035, 0.050, smoothstep(0.10, 0.40, melt));
                out.base = mix(out.base, 0.38 * soaked, melt_water);
                out.roughness = mix(out.roughness, thaw_water_floor, melt_water);
                out.fresnel_scale = mix(out.fresnel_scale, 0.08, melt_water * (1.0 - metalness));
            }
            if hard_surface > 0.01 {
                let rim_bias = (1.0 - pool) * 0.24;
                let puddle_ice = smoothstep(0.05, 0.52, ice_cover + rim_bias);
                let detail_fade = 1.0 - smoothstep(0.03, 0.20, footprint);
                var crack = 0.0;
                var plate_id = 0.5;
                if pool > 0.28 && hard_surface > 0.15 && crack_thaw_gate > 0.01
                    && detail >= 0.5 && footprint <= 0.20
                {
                    let warp = vec2(
                        rain_noise(at.xz * 2.1 + vec2(4.3, 1.7)) - 0.5,
                        rain_noise(at.zx * 2.1 + vec2(11.9, 7.2)) - 0.5,
                    ) + 0.35 * vec2(
                        rain_noise(at.xz * 6.3 + vec2(2.1, 9.4)) - 0.5,
                        rain_noise(at.zx * 6.3 + vec2(15.7, 3.8)) - 0.5,
                    );
                    let vor = weather_voronoi(at.xz * 3.2 + warp * 0.65);
                    crack = (1.0 - smoothstep(0.0, 0.055, vor.x)) * detail_fade
                        * smoothstep(0.28, 0.52, pool) * hard_surface * crack_thaw_gate;
                    plate_id = mix(0.5, vor.y, crack_thaw_gate);
                }
                let rim_frost = smoothstep(0.0, 0.40, puddle_ice) * (1.0 - smoothstep(0.40, 0.92, puddle_ice))
                    + (1.0 - smoothstep(0.02, 0.38, pool)) * 0.55;
                let deep_pool = smoothstep(0.18, 0.42, pool);
                let blend_ice = pool * deep_pool * puddle_ice * hard_surface
                    * (1.0 - thaw_pool) * (1.0 - 0.96 * smoothstep(0.12, 0.62, melt));
                if blend_ice > 0.005 {
                    var crystal_grain = 0.5;
                    if detail >= 0.5 && footprint <= 0.16 {
                        crystal_grain = rain_noise(at.xz * 22.0 + vec2(3.7, 8.1));
                    }
                    let ice_tint = mix(
                        vec3(0.38, 0.48, 0.58),
                        vec3(0.74, 0.81, 0.88),
                        clamp(crack * 0.85 + rim_frost * 0.52 + (plate_id - 0.5) * 0.14, 0.0, 1.0),
                    );
                    let frosty_rough = mix(0.26, 0.44, clamp(crack * 0.65 + rim_frost * 0.48 + crystal_grain * 0.42, 0.0, 1.0));
                    let ice_rough = mix(frosty_rough, 0.12, thaw_open * 0.70);
                    out.base = mix(out.base, ice_tint, blend_ice * 0.80);
                    out.roughness = mix(out.roughness, ice_rough, blend_ice);
                    var micro_n = vec2(0.0);
                    if detail >= 0.5 && detail_fade > 0.01 {
                        micro_n = vec2(
                            rain_noise(at.xz * 20.0) - 0.5,
                            rain_noise(at.zx * 20.0 + 9.0) - 0.5,
                        ) * (0.06 + 0.16 * crack) * detail_fade;
                    }
                    out.normal = normalize(mix(out.normal, normalize(vec3(micro_n.x, 1.0, micro_n.y)), blend_ice));
                    out.ice = blend_ice;
                }
            }
            // Rough permeable sand/earth freezes in place as matte frost-dusted soil rather than
            // glossy liquid water below freezing or blue cracked-ice tiles.
            let frozen_soil = pool * smoothstep(0.08, 0.55, ice_cover)
                * (1.0 - hard_surface) * (1.0 - thaw_open);
            if frozen_soil > 0.01 {
                let soil_frost = mix(soaked * 1.15, vec3(0.62, 0.67, 0.74), 0.24 * smoothstep(0.25, 0.85, ice_cover));
                out.base = mix(out.base, soil_frost, frozen_soil * 0.65);
                out.roughness = mix(out.roughness, max(roughness * 0.78, 0.62), frozen_soil * 0.90);
                out.normal = normalize(mix(out.normal, normal, frozen_soil * 0.60));
            }
        }
        // Matte-crystalline hoarfrost on cold exposed stone, wood, and sandy riverbanks.
        // Uses smooth geometric `facing.y` and low-frequency macro clustering so sandy riverbanks
        // frost softly instead of speckling, and cold curved boulders stay matte (never chrome).
        let frost_thaw = 1.0 - smoothstep(0.04, 0.52, melt);
        let frost_drive = max(smoothstep(0.05, 0.75, ice_cover) * 0.82, cold * wet * 0.55) * frost_thaw;
        let frost_up = mix(smoothstep(0.58, 0.88, facing.y), smoothstep(0.38, 0.78, facing.y), foliage_canopy);
        let frost_strength = exposed_up * frost_up * frost_drive;
        if frost_strength > 0.02 && snow_cover < 0.82 {
            let macro_cluster = rain_noise(at.xz * 0.65 + vec2(5.2, 1.9));
            let med_cluster = rain_noise(at.xz * 2.1 + at.y * 0.8);
            var crystal = 0.5;
            if detail >= 0.5 && footprint <= 0.14 {
                crystal = rain_noise(at.xz * 9.5 + at.y * 3.0);
            }
            let frost_field = 0.55 * macro_cluster + 0.30 * med_cluster + 0.15 * crystal;
            let puddle_rim = smoothstep(0.0, 0.08, pool) * (1.0 - smoothstep(0.08, 0.42, pool)) * hard_surface;
            let frost = frost_strength
                * clamp(smoothstep(0.18, 0.86, frost_field) + puddle_rim * 0.55, 0.0, 1.0)
                * (1.0 - pool * hard_surface * 0.85);
            out.base = mix(out.base, vec3(0.66, 0.73, 0.82), frost * 0.55);
            let frost_rough = mix(0.56, 0.68, crystal);
            out.roughness = mix(out.roughness, max(out.roughness, frost_rough), frost * 0.82);
            out.normal = normalize(mix(out.normal, facing, frost * 0.38));
            out.ice = max(out.ice, frost * 0.65);
        }
    }

    // 4. Snow accumulation: shelter-masked, steep-cliff shedding, pine-bough catching, windward
    // drifts & sastrugi ripples, pillowed mortar burial, and softly feathered slushy melt.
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
        var fine_pack = 0.5;
        if detail >= 0.5 && footprint <= 0.22 {
            fine_pack = rain_noise(at.xz * 3.4 + at.y * 2.1);
        }

        // Separate slope thresholds so all pine bough tiers catch natural snowy blankets and gentle
        // meadow/boulder slopes hold lush drifts, while steep rocky cliffs shed snow cleanly to
        // expose dark rugged granite faces and ledges.
        let base_max = max(max(base.r, base.g), base.b);
        let base_min = min(min(base.r, base.g), base.b);
        let base_sat = (base_max - base_min) / max(base_max, 0.02);
        let rocky_surface = smoothstep(0.62, 0.74, roughness) * (1.0 - metalness)
            * (1.0 - smoothstep(0.32, 0.52, base_sat)) * (1.0 - max(foliage_canopy, turf));
        let foliage_up = smoothstep(0.32, 0.52, facing.y);
        let gentle_up = smoothstep(0.62, 0.84, facing.y);
        let rock_up = smoothstep(0.72, 0.90, facing.y);
        let ground_up = mix(gentle_up, rock_up, rocky_surface);
        let upward = mix(ground_up, foliage_up, foliage_canopy);
        let flat_slope = mix(
            mix(smoothstep(0.64, 0.86, facing.y), smoothstep(0.74, 0.92, facing.y), rocky_surface),
            smoothstep(0.36, 0.58, facing.y),
            foliage_canopy,
        );
        // Windward faces (facing into incoming wind, i.e. -dot(facing.xz, wind_dir) > 0) and hollows bank deeper.
        // Damp hollow banking during warm thaw so receding snow never forms straight lines along minor stone seams.
        let windward = -dot(facing.xz, wind_dir) * (0.30 * wind_sculpt);
        let hollow_drift = clamp(7.0 * reach.hollow, -0.18, 0.45) * (1.0 - 0.85 * melt_active);
        let drift_height = 0.50 * drift_macro + 0.32 * sastrugi + (0.18 * fine_pack) * flat_slope
            + windward + hollow_drift;

        // Flat and gently pitched open roofs/terraces (facing.y > 0.88, open > 0.7) catch a lush
        // pillowed snow cap even at moderate snow_cover (0.55..0.60), while leaving frozen puddles readable.
        let flat_cap = smoothstep(0.86, 0.96, facing.y) * smoothstep(0.65, 0.88, exposed)
            * (1.0 - smoothstep(0.05, 0.35, pool));
        let roof_catch = flat_cap * smoothstep(0.32, 0.56, snow_cover)
            * (1.0 - smoothstep(0.05, 0.38, melt)) * 0.34;

        // Smooth sheltered edge around roofs, eaves, and terrace steps; warm melt widens the
        // transition with multi-octave organic dithering so snow recedes softly into damp slush
        // rather than sharp binary spots, chalk veins, or straight horizontal seam lines.
        var melt_dither = 0.0;
        if melt_active > 0.005 {
            let melt_mid = rain_noise(at.xz * 1.35 + vec2(9.2, 4.7));
            var melt_fine = 0.5;
            if detail >= 0.5 && footprint <= 0.16 {
                melt_fine = rain_noise(at.zx * 4.8 + vec2(17.3, 2.9));
            }
            melt_dither = (0.55 * melt_mid + 0.45 * melt_fine - 0.5) * 0.24 * melt_active;
        }
        let snow_open = smoothstep(0.06, 0.88, exposed + melt_dither * 0.55);
        let pitched_shed = 0.14 * melt_active * (1.0 - smoothstep(0.994, 0.9985, facing.y));
        let melt_patch = melt * (0.14 + 0.16 * (1.0 - drift_macro) + 0.10 * (1.0 - sastrugi)) + pitched_shed;
        let ice_shed = out.ice * 0.24 * (1.0 - smoothstep(0.65, 0.88, snow_cover));
        let cliff_shed = rocky_surface * (1.0 - rock_up) * 0.42;
        let threshold = mix(0.92, -0.18, snow_cover) + melt_patch + ice_shed + cliff_shed;
        let edge_lo = mix(0.16, 0.28, melt_active);
        let edge_hi = mix(0.20, 0.30, melt_active);
        var snow_depth = snow_open * upward
            * smoothstep(threshold - edge_lo, threshold + edge_hi, drift_height + roof_catch + melt_dither);
        // Standing liquid meltwater melts snow softly on contact so warm-thaw puddles stay glossy and open.
        snow_depth *= 1.0 - smoothstep(0.08, 0.62, pool * thaw_open);

        if snow_depth > 0.005 {
            // Active melt feathers receding snow into dark wet translucent granular slush.
            let margin = 1.0 - smoothstep(0.15, 0.85, snow_depth);
            let thin_thaw = 1.0 - smoothstep(0.30, 0.92, snow_cover);
            let slush = melt_active * clamp(0.62 + 0.28 * thin_thaw + 0.38 * margin, 0.0, 1.0);
            let crest = smoothstep(0.24, 0.78, 0.68 * sastrugi + 0.32 * drift_macro);
            // Calibrated linear snow albedo preserves cool-blue sastrugi troughs and creamy drift
            // relief with ample headroom below #FFFFFF clipping under direct winter sun.
            let fresh_snow = mix(vec3(0.28, 0.35, 0.45), vec3(0.37, 0.42, 0.50), crest);
            let permeable_slush = max(permeable_soil, green_veg);
            let stone_slush = mix(soaked * 1.10 + vec3(0.03, 0.035, 0.045), vec3(0.16, 0.19, 0.23), 0.42);
            let ground_slush = mix(soaked * 1.08 + vec3(0.025, 0.03, 0.035), vec3(0.14, 0.16, 0.19), 0.36);
            let slush_col = mix(stone_slush, ground_slush, permeable_slush);
            let snow_col = mix(fresh_snow, slush_col, slush * 0.92);

            // Soften underlying bumpy normals under pillowy snow; compute sculpted wind-aligned
            // sastrugi relief normals on near snow at High/Ultra tiers with 2 forward-difference taps.
            var wind_n = vec3(0.0);
            if detail >= 1.5 && footprint <= 0.20 {
                let d_eps = 0.18;
                let r_dx = rain_noise(ripple_phase + vec2(d_eps * 0.42, 0.0)) - sastrugi;
                let r_dz = rain_noise(ripple_phase + vec2(0.0, d_eps * 1.45)) - sastrugi;
                let g_along = r_dx * 5.6 + (drift_macro - 0.5) * 0.32;
                let g_across = r_dz * 4.6 + (fine_pack - 0.5) * 0.20;
                let ripple_amp = (0.58 + 0.52 * wind_sculpt) * snow_depth * (1.0 - 0.75 * slush)
                    * (1.0 - smoothstep(0.04, 0.20, footprint));
                wind_n = vec3(
                    wind_dir.x * g_along + wind_perp.x * g_across,
                    0.0,
                    wind_dir.y * g_along + wind_perp.y * g_across,
                ) * (-ripple_amp);
            }
            // Thick snowpack visibly pillows over paver grout joints and sand ripples before adding
            // sculpted sastrugi relief normals; scale flattening down strongly as snow turns to slush
            // so underlying sand ripples and stone textures re-emerge naturally during thaw.
            let bury = smoothstep(0.18, 0.58, snow_depth) * (1.0 - melt_active * 0.72);
            let soft_melt_cover = mix(snow_depth, snow_depth * smoothstep(0.0, 0.55, snow_depth), melt_active * 0.60);
            let base_cover = clamp(soft_melt_cover + 0.42 * bury, 0.0, 1.0);
            let norm_bury = base_cover * (1.0 - 0.85 * slush);
            let flat_n = normalize(mix(
                out.normal,
                facing,
                clamp(0.86 * norm_bury + 0.14 * bury * (1.0 - slush), 0.0, 0.995),
            ));
            let pillow_n = normalize(flat_n + wind_n);

            // Keep melting slush genuinely rough granular matte on both permeable soils/sand and
            // impermeable stone/slate/wood so low direct sun never clips thawing patios or riverbanks.
            let slush_rough = mix(mix(0.76, 0.84, slush), mix(0.78, 0.88, slush), permeable_slush);
            out.base = mix(out.base, snow_col, base_cover);
            out.metalness = mix(out.metalness, 0.0, base_cover);
            out.roughness = mix(out.roughness, slush_rough, base_cover);
            out.normal = pillow_n;
            out.snow = base_cover * (1.0 - 0.85 * slush);
            out.fresnel_scale = mix(out.fresnel_scale, 0.08, base_cover * melt_active);
        }
    }

    return out;
}
