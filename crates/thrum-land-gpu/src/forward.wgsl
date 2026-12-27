// The ground as the scene's own light finds it.
struct GroundOutput {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) material: u32,
    @location(2) normal: vec3<f32>,
    @location(3) world_position: vec3<f32>,
    @location(4) clip_delta: vec4<f32>,
    @location(5) @interpolate(flat) history_valid: u32,
    @location(6) current_clip: vec4<f32>,
    @location(8) @interpolate(flat) plant_cover: vec2<f32>,
    @location(9) slid: f32,
    @location(10) @interpolate(flat) corner: vec2<i32>,
    // The page's level, its soils or picture, the coarser page's picture, how sharp both are.
    @location(11) @interpolate(flat) picture: vec4<u32>,
    // The plane a vertex lies on, for a Sun that is traced by rays.
    @location(12) surface: vec4<f32>,
}

@group(2) @binding(6) var ground_near: texture_2d_array<u32>;
@group(2) @binding(7) var ground_painted: texture_2d_array<f32>;
@group(2) @binding(8) var ground_paint_sampler: sampler;

@vertex fn ground_vertex(@builtin(vertex_index) index: u32, square: GroundPatch) -> GroundOutput {
    let point = ground_point(index, square);
    let world = vec4(point.world, 1.0);
    var output: GroundOutput;
    output.position = view.view_proj * world;
    output.current_clip = view.unjittered_view_proj * world;
    output.world_position = point.world;
    output.normal = point.normal;
    output.uv = point.local;
    output.history_valid = ground.history;
    // It stands still: last frame's place comes from last frame's camera.
    output.clip_delta = select(vec4(0.0),
        (view.previous_view_proj - view.unjittered_view_proj) * world, ground.history != 0u);
    output.slid = point.slid;
    output.corner = square.corners.zw;
    output.picture = vec4(square.shape.x, square.picture.xyz);
    // From the land's own corner, so that small triangles far from the middle keep their gap.
    let from_corner = vec3(point.local.x, point.world.y, point.local.y) * vec3(ground.cell, 1.0, ground.cell);
    output.surface = vec4(from_corner, dot(from_corner, point.normal));
    return output;
}

fn ground_plain(input: GroundOutput) -> VertexOutput {
    var output: VertexOutput;
    output.position = input.position;
    output.uv = input.uv;
    output.material = input.material;
    output.world_position = input.world_position;
    output.clip_delta = input.clip_delta;
    output.history_valid = input.history_valid;
    output.current_clip = input.current_clip;
    output.plant_cover = input.plant_cover;
    output.normal = normalize(input.normal);
    return ground_receives(output, input.surface);
}

struct GroundSurface {
    colour: vec3<f32>,
    occlusion: f32,
    normal: vec3<f32>,
    roughness: f32,
    metal: f32,
    varies: f32,
    // How much of it is lit as standing grass, and how much of it has any.
    grass: f32,
    grown: f32,
}

// Near ground: two soils and a share at each corner of the triangle. Equal ones are merged, and the
// three there is most of are shown.
fn ground_near_look(layer: u32, local: vec2<f32>, place: GroundPlace) -> GroundLook {
    let cell = clamp(vec2<i32>(floor(local)), vec2(0), vec2(63));
    let f = clamp(local - vec2<f32>(cell), vec2(0.0), vec2(1.0));
    let east = f.x > f.y;
    let corners = vec3(
        textureLoad(ground_near, cell, layer, 0).r,
        textureLoad(ground_near, cell + select(vec2(0, 1), vec2(1, 0), east), layer, 0).r,
        textureLoad(ground_near, cell + vec2(1), layer, 0).r);
    let most = corners & vec3(255u);
    let less = (corners >> vec3(8u)) & vec3(255u);
    if all(most == most.xxx) && all(less == most.xxx) { return ground_soil(most.x, place); }
    let share = vec3<f32>((corners >> vec3(16u)) & vec3(255u)) / 255.0;
    let first = 1.0 - max(f.x, f.y);
    let last = min(f.x, f.y);
    let weights = vec3(first, 1.0 - first - last, last);
    var ids = vec3(999u);
    var shares = vec3(0.0);
    for (var index = 0u; index < 6u; index++) {
        let id = select(less[index % 3u], most[index % 3u], index < 3u);
        if any(ids == vec3(id)) { continue; }
        let held = dot(select(vec3(0.0), weights * (1.0 - share), most == vec3(id))
            + select(vec3(0.0), weights * share, less == vec3(id)), vec3(1.0));
        if held > shares.x { ids = vec3(id, ids.xy); shares = vec3(held, shares.xy); }
        else if held > shares.y { ids = vec3(ids.x, id, ids.y); shares = vec3(shares.x, held, shares.y); }
        else if held > shares.z { ids.z = id; shares.z = held; }
    }
    return ground_meet(ids, shares, place);
}

// Texels of a painted page: its cells, and as many again as two cells past either edge.
const GROUND_TEXELS: f32 = 272.0;

// What a pixel covers of a page's picture, made wider all round by so much. Its two ways may lie
// nearly along each other, so the long and the short way across it are found first: a picture that is
// still coarse has nothing in its finer mips.
fn ground_widened(dx: vec2<f32>, dy: vec2<f32>, more: f32) -> mat2x2<f32> {
    let xx = dx.x * dx.x + dy.x * dy.x + more * more;
    let yy = dx.y * dx.y + dy.y * dy.y + more * more;
    let xy = dx.x * dx.y + dy.x * dy.y;
    let middle = 0.5 * (xx + yy);
    let apart = length(vec2(0.5 * (xx - yy), xy));
    let turn = 0.5 * atan2(2.0 * xy, xx - yy);
    let along = vec2(cos(turn), sin(turn));
    return mat2x2(along * sqrt(middle + apart),
        vec2(-along.y, along.x) * sqrt(max(middle - apart, more * more)));
}

// How light a page's ground is over some twenty cells, and how open to the sky. Its coarsest mip is
// two cells wide, so this is nine reads of that one.
fn ground_mean(layer: u32, cells: vec2<f32>) -> vec2<f32> {
    let uv = (cells + 2.0) * 4.0 / GROUND_TEXELS;
    var mean = textureSampleLevel(ground_painted, ground_paint_sampler, uv, layer * 2u, 3.0);
    for (var side = 0u; side < 8u; side++) {
        let turn = 0.4 + f32(side) * 0.7853982;
        let aside = vec2(cos(turn), sin(turn)) * select(16.0, 40.0, (side & 1u) == 1u);
        mean += textureSampleLevel(ground_painted, ground_paint_sampler, uv + aside / GROUND_TEXELS,
            layer * 2u, 3.0);
    }
    mean /= 9.0;
    return vec2(dot(mean.rgb * mean.rgb, vec3(0.3, 0.6, 0.1)), min(mean.a / 0.75, 1.0));
}

// How a page's ground leans within so much of its picture.
fn ground_leans(layer: u32, cells: vec2<f32>, wide: f32) -> vec3<f32> {
    let uv = (cells + 2.0) * 4.0 / GROUND_TEXELS;
    let leans = textureSampleGrad(ground_painted, ground_paint_sampler, uv, layer * 2u + 1u,
        vec2(wide, 0.0), vec2(0.0, wide)).xy * 2.0 - 1.0;
    return vec3(leans.x, sqrt(max(1.0 - dot(leans, leans), 0.0)), leans.y);
}

// Far ground, from a page's picture. One that is still coarse is read no more sharply than it is.
fn ground_far_look(layer: u32, cells: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, blur: f32) -> GroundSurface {
    let uv = (cells + 2.0) * 4.0 / GROUND_TEXELS;
    var wide = dx * (4.0 / GROUND_TEXELS);
    var deep = dy * (4.0 / GROUND_TEXELS);
    if blur > 1.0 {
        let both = ground_widened(wide, deep, 1.08 * sqrt(blur * blur - 1.0) / GROUND_TEXELS);
        wide = both[0];
        deep = both[1];
    }
    let first = textureSampleGrad(ground_painted, ground_paint_sampler, uv, layer * 2u, wide, deep);
    let second = textureSampleGrad(ground_painted, ground_paint_sampler, uv, layer * 2u + 1u, wide, deep);
    let flat_part = second.xy * 2.0 - 1.0;
    let normal = vec3(flat_part.x, sqrt(max(1.0 - dot(flat_part, flat_part), 0.0)), flat_part.y);
    return GroundSurface(first.rgb * first.rgb, min(first.a / 0.75, 1.0), normal, second.z,
        saturate(second.w * 8.0 - 7.0), min(second.w, 0.75), saturate(first.a * 4.0 - 3.0), saturate(first.a * 4.0 - 3.0));
}

// The Sun lights no lump on a slope that it does not reach, and one that it only grazes no more
// than a little: what shades a slope is found for the slope and not for its lumps.
fn ground_lit(normal: vec3<f32>, slope: vec3<f32>) -> vec3<f32> {
    let sun = light.direction_to_light.xyz;
    let most = max(dot(slope, sun), 0.0) * 6.0;
    return normalize(normal - sun * max(dot(normal, sun) - most, 0.0));
}

// Smooth low-frequency world-space macro field in [0, 1] shared between terrain (`forward.wgsl`)
// and grass blades (`blades.wgsl`) so frost clustering and snow-drift burial align across metres
// without high-frequency blade-by-blade salt-and-pepper contrast.
fn grass_macro_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let s = f * f * (3.0 - 2.0 * f);
    let c = vec2<i32>(i);
    return mix(
        mix(ground_hash(c), ground_hash(c + vec2(1, 0)), s.x),
        mix(ground_hash(c + vec2(0, 1)), ground_hash(c + vec2(1, 1)), s.x),
        s.y,
    );
}

fn grass_winter_macro(xz: vec2<f32>) -> f32 {
    let n0 = grass_macro_noise(xz * 0.14 + vec2(3.1, 7.4));
    let n1 = grass_macro_noise(
        vec2(xz.x * 0.06 - xz.y * 0.05, xz.x * 0.05 + xz.y * 0.06) + vec2(11.3, 2.7),
    );
    return smoothstep(0.14, 0.86, 0.68 * n0 + 0.32 * n1);
}

fn grass_local_snow(snow_cover: f32, macro_drift: f32, melt: f32) -> f32 {
    if snow_cover <= 0.01 { return 0.0; }
    let melt_active = smoothstep(0.04, 0.34, melt);
    let melt_shift = melt * (0.30 + 0.24 * (1.0 - macro_drift));
    let lo = 0.14 + melt_shift;
    let hi = mix(0.56, 0.64, melt_active) + melt_shift;
    return smoothstep(lo, hi, snow_cover + (macro_drift - 0.5) * 0.34);
}

// Single-plane explicit-LOD macro variation for Performance terrain and planar mirror reflections:
// replaces 4..18 8x-anisotropic texture reads with 2..5 bilinear reads while preserving the same
// 97 m / 29.3 m colour warmth, meadow tuft mottling, and cliff block relief.
fn ground_vary_fast(place: GroundPlace, varies: f32, grass: f32, painted: f32, shows: f32) -> GroundVary {
    let rock = saturate(varies * 2.0 - 0.5);
    let earth = min(varies * 4.0, 1.0) - rock;
    let an = abs(place.normal);
    var side = 1u;
    var seen = ground_top(place);
    if place.normal.y <= 0.55 {
        if an.x >= an.y && an.x >= an.z {
            side = 0u;
            seen = ground_x_side(place);
        } else if an.z >= an.y {
            side = 2u;
            seen = ground_z_side(place);
        }
    }
    let wide = 1.0 / 97.0;
    let close = 1.0 / 29.3;
    let turn = mat2x2<f32>(0.8290376, 0.5591929, -0.5591929, 0.8290376);
    let tex_side = f32(textureDimensions(ground_pictures).x);
    let grad = max(length(seen.dx), length(seen.dy)) * tex_side;
    let lod_wide = clamp(log2(max(grad * wide, 1.0)), 0.0, 10.0);
    let lod_close = clamp(log2(max(grad * close, 1.0)), 0.0, 10.0);
    let at = turn * seen.at * close + 0.41;
    let first = textureSampleLevel(ground_pictures, ground_sampler, seen.at * wide, 0, lod_wide) - 0.5;
    let second = textureSampleLevel(ground_pictures, ground_sampler, at, 0, lod_close) - 0.5;
    var light = 1.0 + (first.r + second.r) * 0.9 * earth + (first.a + second.a) * 0.85 * rock;
    var warm = (first.g + second.g * 0.5) * (earth + 0.4 * rock);
    let tufts = first.b * 0.55 + second.b;
    var bends = vec3(0.0);
    if rock > 0.02 || grass <= 0.5 {
        let rise_close = textureSampleLevel(ground_pictures, ground_sampler, at, 1, lod_close) - 0.5;
        let lumps = (rise_close.xy * turn) * 0.85;
        var blocks = (rise_close.zw * turn) * 1.25;
        if rock * painted > 0.02 {
            let small = 1.0 / 8.9;
            let lod_small = clamp(log2(max(grad * small, 1.0)), 0.0, 10.0);
            let third = textureSampleLevel(ground_pictures, ground_sampler, seen.at * small, 0, lod_small) - 0.5;
            let rise_small = textureSampleLevel(ground_pictures, ground_sampler, seen.at * small, 1, lod_small) - 0.5;
            light += third.a * 0.8 * rock * painted;
            blocks += rise_small.zw * 0.8 * painted;
        }
        bends = ground_bends(lumps * earth + blocks * rock, place.normal, side);
    }
    light = 1.0 + (max(light, 0.25) * (1.0 + 0.85 * tufts * grass) - 1.0) * shows;
    warm *= mix(0.34, 0.17, grass);
    return GroundVary(vec3(light * (1.0 + warm), light, light * (1.0 - warm)), bends, tufts);
}

fn ground_finish_surface(base: GroundSurface, input: GroundOutput, place: GroundPlace,
    v: vec3<f32>) -> GroundSurface {
    var surface = base;
    surface.normal = ground_lit(surface.normal, place.normal);
    var snow_bury = 0.0;
    var cold_frost = 0.0;
    var macro_drift = 0.5;
    var turf_wet = 0.0;
    var turf_melt = 0.0;
    var turf_open = 1.0;
    if surface.grown > 0.0 || surface.grass > 0.0 {
        let gw = grass_weather_factors(input.world_position, place.normal, 1.0);
        turf_wet = gw.wet;
        turf_melt = gw.melt;
        if gw.snow > 0.01 || gw.ice > 0.12 {
            let weather_open = grass_weather_open(input.world_position);
            turf_open = weather_open;
            let open_snow = gw.snow * weather_open;
            let open_ice = gw.ice * mix(0.55, 1.0, weather_open);
            let slope_hold = smoothstep(0.44, 0.72, place.normal.y);
            macro_drift = grass_winter_macro(input.world_position.xz);
            let frost_thaw = 1.0 - smoothstep(0.04, 0.42, gw.melt);
            cold_frost = smoothstep(0.12, 0.70, open_ice) * slope_hold * frost_thaw;
            snow_bury = grass_local_snow(open_snow, macro_drift, gw.melt) * slope_hold;
        }
    }
    let winter_ground = clamp(max(snow_bury, cold_frost * 0.80), 0.0, 1.0);
    if surface.grass > 0.0 {
        let sun_dir = light.direction_to_light.xyz;
        // Smoothly taper grass-canopy back-scatter & occlusion near the solar terminator so
        // `grass_canopy`'s `falls <= 0` branch never produces a hard scalloped step contour on
        // low-sun hillsides, and fade the standing canopy out as frost or snow covers the turf.
        let sun_fade = smoothstep(0.0, 0.10, dot(place.normal, sun_dir));
        let canopy_weight = surface.grass * (1.0 - winter_ground) * sun_fade;
        if canopy_weight > 0.0 {
            let canopy = grass_canopy(surface.colour, place.normal, v, sun_dir);
            surface.colour = mix(surface.colour, canopy.colour, canopy_weight);
            surface.normal = normalize(mix(surface.normal, canopy.normal, canopy_weight));
            surface.occlusion = mix(surface.occlusion, canopy.occlusion, canopy_weight);
            surface.roughness = mix(surface.roughness, 0.92, canopy_weight);
        }
    }
    let turf_cover = max(surface.grown, surface.grass);
    // Fibrous meadow turf and grass-canopy soil stay genuinely matte regardless of sun angle so
    // storm wetting never drops meadow terrain into glossy stone film, sloped mirror runoff, or
    // standing mirror puddles across level grassy meadows.
    let turf = turf_cover * (1.0 - snow_bury);
    if turf > 0.0 {
        surface.roughness = max(surface.roughness, mix(0.0, 0.95, turf));
        let liquid_wet = turf_wet * (1.0 - clamp(max(cold_frost, snow_bury), 0.0, 1.0));
        if liquid_wet > 0.01 {
            let damp_turf = smoothstep(0.15, 0.65, turf) * smoothstep(0.01, 0.15, liquid_wet);
            let min_r = min(surface.colour.r, max(surface.colour.g / 1.35, 0.008));
            let target_r = mix(surface.colour.r, min_r, damp_turf);
            let target_b = min(surface.colour.b, target_r);
            let floor_g = max(max(target_r, target_b), 0.01) * 1.35;
            let target_g = mix(surface.colour.g, max(surface.colour.g, floor_g), damp_turf);
            let lifted = vec3(target_r, target_g, target_b);
            let old_lum = max(dot(surface.colour, vec3(0.3, 0.6, 0.1)), 1e-4);
            let new_lum = max(dot(lifted, vec3(0.3, 0.6, 0.1)), 1e-4);
            surface.occlusion *= clamp(old_lum / new_lum, 0.55, 1.0);
            surface.colour = lifted;
        }
    }
    // Cohesive cold-frost & macro snow-drift transition on meadow ground beneath frosted grass:
    // desaturates green turf toward muted cold winter sage, smooths per-texel soil bumps into the
    // hillside slope, and blends macro snow drifts cleanly into snowpack continuity without stark
    // 1-texel speckles between blades.
    if turf_cover > 0.0 && (cold_frost > 0.005 || snow_bury > 0.005) {
        let melt_active = smoothstep(0.04, 0.34, turf_melt);
        let winter_turf = mix(surface.colour, vec3(0.16, 0.20, 0.19), cold_frost * 0.72);
        let macro_frost = cold_frost * smoothstep(0.16, 0.86, macro_drift) * 0.44
            * mix(0.20, 1.0, turf_open);
        var winter_col = mix(winter_turf, vec3(0.36, 0.42, 0.48), macro_frost);
        let fresh_drift = mix(vec3(0.38, 0.44, 0.52), vec3(0.45, 0.50, 0.58), macro_drift);
        let slush_drift = vec3(0.24, 0.28, 0.31);
        let drift_snow = mix(fresh_drift, slush_drift, melt_active);
        winter_col = mix(winter_col, drift_snow, clamp(snow_bury * mix(0.94, 0.72, melt_active), 0.0, 0.96));
        // Pre-compensate for `rain_wetted`'s wet-pore darkening where `rain_wetted` leaves turf
        // exposed below snow threshold so ground drifts and frosted turf stay luminance-matched
        // to `blades.wgsl` in both sun and shadow (disabled during active melt so damp slush stays
        // muted and dark rather than lifting toward bright white).
        let wet_pore = smoothstep(0.05, 0.45, turf_wet) * (1.0 - melt_active);
        let pore_comp = winter_col / (vec3(0.46) + 0.54 * winter_col);
        winter_col = mix(winter_col, pore_comp, wet_pore * 0.85);
        surface.colour = mix(surface.colour, winter_col, turf_cover);
        let norm_calm = clamp(max(cold_frost * 0.70, snow_bury * 0.92), 0.0, 0.94) * turf_cover;
        surface.normal = normalize(mix(surface.normal, place.normal, norm_calm));
        // Keep frozen/snowy meadow turf above hard-surface puddle roughness (>= 0.91) while
        // `rain_wetted` applies calibrated 0.76 snowpack roughness wherever snowpack accumulates.
        surface.roughness = max(surface.roughness, mix(0.84, 0.92, turf_cover));
        let occ_target = mix(0.84, mix(0.96, 0.78, melt_active), snow_bury);
        let occ_blend = clamp(max(cold_frost * 0.60, snow_bury), 0.0, 1.0) * turf_cover;
        surface.occlusion = mix(surface.occlusion, max(surface.occlusion, occ_target), occ_blend);
        if snow_bury > 0.0 {
            surface.grown *= 1.0 - snow_bury * 0.85;
        }
    }
    return surface;
}

fn ground_sample_pages(input: GroundOutput, place: GroundPlace, blur: vec2<f32>,
    coarse_mix: f32) -> GroundSurface {
    let dx = place.dx.xz;
    let dy = place.dy.xz;
    let level = input.picture.x;
    let stride = f32(1u << level) * ground.cell;
    var surface: GroundSurface;
    if level == 0u {
        if coarse_mix < 1.0 {
            // Whole pictures of soils from the world's own middle, so that pages meet.
            let look = ground_near_look(input.picture.y, input.uv, place);
            surface.colour = look.colour;
            surface.occlusion = look.occlusion;
            surface.normal = normalize(place.normal - look.bends);
            surface.roughness = look.roughness;
            surface.metal = look.metal;
            surface.varies = look.varies;
            if look.grown > 0.0 {
                // Near by it lies in the shade of the blades on it. Farther off it takes over from them.
                let thinned = grass_fills(distance(input.world_position, ground.grass_eye),
                    ground.grass_near, ground.grass_thins);
                // So does it from blades that a picture leaves out, as far as wider ones do not hide it.
                // A view that draws no blades has nothing but it.
                let far = select(1.0, 1.0 - (1.0 - thinned) * pow(max(ground.grass_wider, 1.0), -0.67),
                    GROUND_HAS_BLADES);
                // The lower the Sun, the less of it comes down between them.
                let shade = mix(0.24, 0.72, saturate(light.direction_to_light.y * 1.3));
                surface.grown = look.grown;
                surface.grass = look.grown * far;
                surface.colour = mix(surface.colour * mix(1.0, shade, look.grown), look.leaf / look.grown,
                    surface.grass);
                surface.normal = normalize(mix(surface.normal, place.normal, surface.grass));
            }
        }
    } else {
        surface = ground_far_look(input.picture.y, input.uv / f32(1u << level), dx / stride,
            dy / stride, blur.x);
    }
    if coarse_mix > 0.0 {
        // The same ground as the coarser page has it, which is all there is once it has slid.
        let side = i32(128u << level);
        let inside = vec2<f32>(input.corner & vec2(side - 1)) + input.uv;
        let coarse = ground_far_look(input.picture.z, inside / f32(2u << level),
            dx / (2.0 * stride), dy / (2.0 * stride), blur.y);
        if level == 0u && coarse_mix >= 1.0 {
            surface = coarse;
        } else {
            surface.colour = mix(surface.colour, coarse.colour, coarse_mix);
            surface.occlusion = mix(surface.occlusion, coarse.occlusion, coarse_mix);
            surface.normal = normalize(mix(surface.normal, coarse.normal, coarse_mix));
            surface.roughness = mix(surface.roughness, coarse.roughness, coarse_mix);
            surface.metal = mix(surface.metal, coarse.metal, coarse_mix);
            surface.varies = mix(surface.varies, coarse.varies, coarse_mix);
            surface.grass = mix(surface.grass, coarse.grass, coarse_mix);
            surface.grown = mix(surface.grown, coarse.grown, coarse_mix);
        }
    }
    return surface;
}

fn ground_surface_full(input: GroundOutput, world_dx: vec3<f32>, world_dy: vec3<f32>) -> GroundSurface {
    let bias = exp2(view.mip_bias);
    let place = GroundPlace(input.world_position, normalize(input.normal),
        world_dx * bias, world_dy * bias);
    let level = input.picture.x;
    let blur = vec2<f32>(vec2(input.picture.w & 255u, (input.picture.w >> 8u) & 255u)) / 32.0
        * max(0.85 / max(place.normal.y, 0.1), 1.0);
    let steep = smoothstep(0.80, 0.50, place.normal.y);
    let to_eye = view.camera_xyz_time.xyz - input.world_position;
    let eye_dist = length(to_eye);
    let v = to_eye / max(eye_dist, 1e-6);
    let squarely = smoothstep(0.15, 0.75, dot(place.normal, v));
    let deep_snow = ground_deep_snow();
    let snow_far = deep_snow * smoothstep(0.72, 0.84, place.normal.y) * smoothstep(10.0, 18.0, eye_dist);
    var perf_far = 0.0;
    if level == 0u && level < ground.top {
        perf_far = snow_far;
    }
    let coarse_mix = max(input.slid, perf_far);
    var surface = ground_sample_pages(input, place, blur, coarse_mix);
    let painted = select(1.0, coarse_mix, level == 0u);
    let rock = saturate(surface.varies * 2.0 - 0.5);
    let dull = rock * (1.0 - squarely);
    if max(steep, dull) * painted > 0.0 {
        let page = select(vec2(input.picture.y, level), vec2(input.picture.z, level + 1u), level == 0u);
        let inside = vec2<f32>(input.corner & vec2(i32(64u << page.y) - 1)) + input.uv;
        let cells = inside / f32(1u << page.y);
        let leans = ground_leans(page.x, cells, 6.0 / GROUND_TEXELS);
        surface.normal = normalize(mix(surface.normal, leans, 0.85 * max(steep, dull) * painted));
        if dull > 0.02 {
            let mean = ground_mean(page.x, cells);
            let light = max(dot(surface.colour, vec3(0.3, 0.6, 0.1)), 1e-3);
            surface.colour *= mix(1.0, clamp(mean.x / light, 0.4, 2.5), 0.9 * dull * painted);
            surface.occlusion = mix(surface.occlusion, mean.y, 0.9 * dull * painted);
        }
    }
    if surface.varies > 0.0 && snow_far < 0.99 {
        let shows = mix(mix(mix(0.2, 0.05, rock), 0.5, surface.grass), 1.0, mix(squarely,
            smoothstep(0.05, 0.5, dot(place.normal, v)), surface.grass));
        let vary = ground_vary(ground_evened(place), surface.varies, surface.grass, painted, shows);
        surface.colour *= vary.tint;
        surface.normal = normalize(surface.normal - vary.bends * (1.0 - 0.7 * surface.grass)
            * mix(1.0, shows, rock * painted));
    }
    return ground_finish_surface(surface, input, place, v);
}

fn ground_surface_fast(input: GroundOutput, world_dx: vec3<f32>, world_dy: vec3<f32>) -> GroundSurface {
    let bias = exp2(view.mip_bias);
    let place = GroundPlace(input.world_position, normalize(input.normal),
        world_dx * bias, world_dy * bias);
    let level = input.picture.x;
    let blur = vec2<f32>(vec2(input.picture.w & 255u, (input.picture.w >> 8u) & 255u)) / 32.0
        * max(0.85 / max(place.normal.y, 0.1), 1.0);
    let steep = smoothstep(0.80, 0.50, place.normal.y);
    let to_eye = view.camera_xyz_time.xyz - input.world_position;
    let eye_dist = length(to_eye);
    let v = to_eye / max(eye_dist, 1e-6);
    let squarely = smoothstep(0.15, 0.75, dot(place.normal, v));
    let deep_snow = ground_deep_snow();
    let snow_far = deep_snow * smoothstep(0.72, 0.84, place.normal.y) * smoothstep(10.0, 18.0, eye_dist);
    var perf_far = 0.0;
    if level == 0u && level < ground.top {
        if !GROUND_HAS_BLADES {
            perf_far = 1.0;
        } else if ground.grass_wider > 2.0 {
            perf_far = max(smoothstep(11.0, 19.0, eye_dist), snow_far);
        } else {
            perf_far = max(smoothstep(26.0, 42.0, eye_dist), snow_far);
        }
    }
    let coarse_mix = max(input.slid, perf_far);
    var surface = ground_sample_pages(input, place, blur, coarse_mix);
    let painted = select(1.0, coarse_mix, level == 0u);
    let rock = saturate(surface.varies * 2.0 - 0.5);
    let dull = rock * (1.0 - squarely);
    if max(steep, dull) * painted > 0.0 {
        let page = select(vec2(input.picture.y, level), vec2(input.picture.z, level + 1u), level == 0u);
        let inside = vec2<f32>(input.corner & vec2(i32(64u << page.y) - 1)) + input.uv;
        let cells = inside / f32(1u << page.y);
        let leans = ground_leans(page.x, cells, 6.0 / GROUND_TEXELS);
        surface.normal = normalize(mix(surface.normal, leans, 0.85 * max(steep, dull) * painted));
    }
    if surface.varies > 0.0 && snow_far < 0.99 {
        let shows = mix(mix(mix(0.2, 0.05, rock), 0.5, surface.grass), 1.0, mix(squarely,
            smoothstep(0.05, 0.5, dot(place.normal, v)), surface.grass));
        let vary = ground_vary_fast(ground_evened(place), surface.varies, surface.grass, painted, shows);
        surface.colour *= vary.tint;
        surface.normal = normalize(surface.normal - vary.bends * (1.0 - 0.7 * surface.grass)
            * mix(1.0, shows, rock * painted));
    }
    return ground_finish_surface(surface, input, place, v);
}

// Fast mapped-shadow lighting path for Performance/Balanced terrain (`grass_wider > 1.38`) and
// planar mirror reflections (`!GROUND_HAS_BLADES`): keeps full rain/puddle/snow/frost wetting,
// underwater water transmission, local lamps, sky IBL, and aerial perspective while replacing the
// heavy PCSS blocker search + wide outline filter with 4-tap bilinear slope-adjusted PCF (1-tap in
// mirror reflections) and skipping shadow lookups entirely under closed overcast (`closed_deck` or
// `cloud <= 0.002`).
fn ground_shade_fast(plain: VertexOutput, surface: GroundSurface, front_facing: bool,
    shadowed: bool, world_dx: vec3<f32>, world_dy: vec3<f32>) -> vec4<f32> {
    let surface_ao = clamp(surface.occlusion, 0.0, 1.0);
    var surface_base = surface.colour;
    var metalness = surface.metal;
    var roughness = surface.roughness;
    var n = surface.normal;
    var v = vec3(0.0, 0.0, -1.0);
    var h = light.half_vector_fresnel.xyz;
    var fresnel_power = light.half_vector_fresnel.w;
    if view_aux.flags.x == 1u {
        v = normalize(view.camera_xyz_time.xyz - plain.world_position);
        let hv = light.direction_to_light.xyz + v;
        h = v;
        if dot(hv, hv) > 0.000001 { h = normalize(hv); }
        fresnel_power = surface_sheen * pow(clamp(1.0 - dot(v, h), 0.0, 1.0), 5.0);
    }
    let rained = ground_wet_surface(plain.world_position, plain.normal, surface_base, metalness,
        roughness, n, world_dx, world_dy);
    surface_base = rained.base;
    metalness = rained.metalness;
    roughness = rained.roughness;
    // Snow and moving puddles can tip a previously visible normal away
    // from the eye. Apply the same final lift as shade_texels after wetting.
    n = rained.normal;
    if front_facing {
        let lift = max(0.0, 0.01 - dot(n, v));
        n = normalize(n + lift * v);
    }
    let l = light.direction_to_light.xyz;
    let path = ground_sun_path(plain.world_position, l);
    let submerged = path.y > 0.5;
    let closed_deck = environment_light.sky_diffuse[2].w != 0.0
        && environment_light.sky_diffuse[4].w >= 0.97;
    let nl = dot(n, l);
    var sun_factor = 0.0;
    var raw_sun = vec3(0.0);
    var cloud = 0.0;
    if !closed_deck && (nl > 0.0 || rained.snow > 0.05) {
        cloud = grass_clouds(plain.world_position);
        if cloud > 0.002 {
            raw_sun = sun_irradiance(plain.world_position);
            if any(raw_sun * scene_storage_scale() > vec3(1e-7)) {
                if shadowed {
                    sun_factor = ground_fast_sun(plain.world_position, plain.normal, !GROUND_HAS_BLADES);
                } else {
                    sun_factor = 1.0;
                }
            }
        }
    }
    let direct_factor = sun_factor * path.x;
    var sun = vec3(0.0);
    if nl > 0.0 && direct_factor > 0.0 && cloud > 0.002 {
        sun = direct_brdf(surface_base, metalness, roughness, n, l, v,
            raw_sun * (direct_factor * cloud), h, fresnel_power);
    }
    sun += ground_weather_extra(plain.world_position, plain.normal, surface_base, metalness,
        roughness, n, v, rained.snow, direct_factor, raw_sun);
    return opaque_radiance(plain, surface_base, metalness, roughness, n, v, surface_ao,
        sun, vec3(0.0), submerged);
}

fn ground_shade_fast_with_derivs(input: GroundOutput, plain: VertexOutput, front_facing: bool,
    shadowed: bool, world_dx: vec3<f32>, world_dy: vec3<f32>) -> vec4<f32> {
    let surface = ground_surface_fast(input, world_dx, world_dy);
    surface_sheen = 1.0 - surface.grown;
    if GROUND_FAST_SHADOWS {
        return ground_shade_fast(plain, surface, front_facing, shadowed, world_dx, world_dy);
    }
    var receiver = unshadowed_receiver(plain);
    if shadowed {
        receiver = ShadowReceiver(plain.world_position, world_dx, world_dy, plain.normal);
    }
    var material: MaterialRecord;
    material.base = vec4(1.0);
    material.surface = vec4(1.0);
    return shade_texels(plain, receiver, front_facing, shadowed, material,
        surface.normal,
        vec4(surface.colour, 1.0), vec4(surface.occlusion, surface.roughness, surface.metal, 1.0),
        vec4(0.0));
}

fn ground_shade_fast_entry(input: GroundOutput, plain: VertexOutput, front_facing: bool,
    shadowed: bool) -> vec4<f32> {
    let world_dx = dpdx(input.world_position);
    let world_dy = dpdy(input.world_position);
    return ground_shade_fast_with_derivs(input, plain, front_facing, shadowed, world_dx, world_dy);
}

fn ground_shade(input: GroundOutput, plain: VertexOutput, front_facing: bool, shadowed: bool) -> vec4<f32> {
    let world_dx = dpdx(input.world_position);
    let world_dy = dpdy(input.world_position);
    let surface = ground_surface_full(input, world_dx, world_dy);
    // Under a fully closed overcast/storm/blizzard cloud deck, direct solar transmittance is near
    // zero across the whole frame, so skipping terrain PCSS shadow lookups is uniform across every
    // pixel/quad and saves >1 ms with zero visible change.
    let closed_deck = environment_light.sky_diffuse[2].w != 0.0
        && environment_light.sky_diffuse[4].w >= 0.97;
    let sun_shadowed = shadowed && !closed_deck;
    var receiver = unshadowed_receiver(plain);
    if sun_shadowed {
        receiver = ShadowReceiver(plain.world_position, world_dx, world_dy, plain.normal);
    }
    var material: MaterialRecord;
    material.base = vec4(1.0);
    material.surface = vec4(1.0);
    // From among blades little is thrown back along the ground, however low the Sun is.
    surface_sheen = 1.0 - surface.grown;
    return shade_texels(plain, receiver, front_facing, sun_shadowed, material,
        surface.normal,
        vec4(surface.colour, 1.0), vec4(surface.occlusion, surface.roughness, surface.metal, 1.0),
        vec4(0.0));
}
