// Deterministic jagged point along the lightning main channel (k = 0..43, cloud base to ground).
// Slight power-curve clustering packs denser 2.2-2.6 m segments in the lower 0..48 m visible sky
// so angular kinks stay crisp all the way down to water impact without smoothing into a curve.
fn bolt_trunk_point(k: u32, strike: vec3<f32>, seed: u32) -> vec3<f32> {
    let t = f32(k) / 43.0;
    let cloud_y = 115.0;
    // Extend slightly below y = 0 so terrain/water depth grounds the bolt without a floating base.
    let y_frac = select(0.0, pow(t, 0.84), t > 1e-5);
    let y = mix(cloud_y, -2.5, y_frac);
    // Sharp envelope keeps angular zig-zag kinks crisp all the way down to water impact.
    let s = max(sin(t * HALF_TURN), 0.0);
    let env = select(0.0, pow(s, 0.25), s > 1e-5);
    let coarse_a = rain_random(vec2(i32(k / 5u), 1), seed) - 0.5;
    let coarse_b = rain_random(vec2(i32(k / 5u) + 1, 1), seed) - 0.5;
    let coarse = mix(coarse_a, coarse_b, f32(k % 5u) / 5.0) * 9.5;
    let mid_a = rain_random(vec2(i32(k / 2u), 2), seed) - 0.5;
    let mid_b = rain_random(vec2(i32(k / 2u) + 1, 2), seed) - 0.5;
    let mid = mix(mid_a, mid_b, f32(k % 2u) * 0.5) * 5.2;
    let fine = (rain_random(vec2(i32(k), 3), seed) - 0.5) * 2.6;
    let jitter = (coarse + mid + fine) * env;
    return vec3(strike.x + jitter.x, y, strike.z + jitter.z);
}

// Deterministic jagged point along a lightning fork or tertiary sub-twig (sub = 0..steps).
// Uses near-linear super-linear outward progression (`pow(s, 1.02)`) and monotonic downward stepping
// so branches peel off at crisp 26-36 deg acute downward angles with zero 90-deg elbows or upward hooks.
fn bolt_branch_point(
    branch_id: u32,
    sub: u32,
    steps: u32,
    origin: vec3<f32>,
    out_dir: vec3<f32>,
    span: f32,
    drop_h: f32,
    kink_scale: f32,
    seed: u32,
) -> vec3<f32> {
    if sub == 0u {
        return origin;
    }
    let s = f32(sub) / f32(steps);
    let depth_dir = vec3(-out_dir.z, 0.0, out_dir.x);
    let c_a = rain_random(vec2(i32(sub / 3u), i32(branch_id) + 30), seed) - 0.5;
    let c_b = rain_random(vec2(i32(sub / 3u) + 1, i32(branch_id) + 30), seed) - 0.5;
    let coarse = mix(c_a, c_b, f32(sub % 3u) / 3.0);
    let m_a = rain_random(vec2(i32(sub / 2u), i32(branch_id) + 40), seed) - 0.5;
    let m_b = rain_random(vec2(i32(sub / 2u) + 1, i32(branch_id) + 40), seed) - 0.5;
    let mid = mix(m_a, m_b, f32(sub % 2u) * 0.5);
    let fine = rain_random(vec2(i32(sub), i32(branch_id) + 50), seed) - 0.5;
    let amp = pow(s, 0.58) * kink_scale;
    let base_out = span * pow(s, 1.02);
    let out_kink = (coarse.x * 2.5 + mid.x * 2.0 + fine.x * 1.45) * amp;
    let out_dist = max(base_out + out_kink, base_out * 0.78 + 0.18 * s);
    let depth_kink = (coarse.y * 2.6 + mid.y * 1.9 + fine.y * 1.35) * amp;
    // Bounded vertical micro-kinks keep every segment progressing cleanly downward.
    let y_kink = (mid.z * 0.70 + fine.z * 0.45) * sin(s * HALF_TURN) * kink_scale;
    return origin + out_dir * out_dist + depth_dir * depth_kink + vec3(0.0, -drop_h * s + y_kink, 0.0);
}

struct ForkSpec {
    origin: vec3<f32>,
    out_dir: vec3<f32>,
    span: f32,
    drop_h: f32,
    trunk_w: f32,
}

fn bolt_primary_fork_spec(
    fork_idx: u32,
    strike: vec3<f32>,
    view_fwd: vec3<f32>,
    view_right: vec3<f32>,
    flip: f32,
    seed: u32,
) -> ForkSpec {
    // Five downward-tapering primary forks anchored from y ~ 52 m down to 12.6 m so 4 roots
    // and all 5 cascading fractal branches frame dramatically in both holistic and close-up views.
    let root_ks = array(19u, 23u, 27u, 31u, 34u);
    let root_k = root_ks[min(fork_idx, 4u)];
    let origin = bolt_trunk_point(root_k, strike, seed);
    let dir_h = rain_random(vec2(i32(fork_idx), 17), seed);
    let side = flip * select(-1.0, 1.0, (fork_idx & 1u) == 0u);
    let depth_bias = (dir_h.x - 0.5) * 0.38;
    let out_dir = normalize(view_right * side + view_fwd * depth_bias);
    let max_drop = max(origin.y - 3.5, 10.0);
    let drop_h = clamp(mix(16.0, 32.0, dir_h.z), 11.0, max_drop);
    // Bias lateral spread slightly outward if the trunk itself bends toward this fork's side
    // so forks always separate cleanly from the main channel rather than hugging parallel beside it.
    let trunk_next = bolt_trunk_point(min(root_k + 5u, 43u), strike, seed);
    let trunk_toward = max(dot(trunk_next - origin, view_right) * side, 0.0);
    let span = clamp(mix(11.0, 21.0, dir_h.y) + trunk_toward * 0.55, drop_h * 0.50, drop_h * 0.74);
    let trunk_w = mix(0.38, 0.22, f32(root_k) / 43.0);
    return ForkSpec(origin, out_dir, span, drop_h, trunk_w);
}

// Branching HDR cloud-to-ground lightning bolt ribbons:
// 43 trunk segments + 5 primary forks x 13 segments (65) + 4 tertiary sub-twigs x 5 segments (20) = 128.
fn lightning_bolt(corner: vec2<f32>, number: u32) -> Drop {
    let seg = number - BOLT_FIRST;
    let power = falls.bolt.w;
    if power <= 0.01 || falls.bolt_meta.y == 0u { return nothing(); }
    let strike = vec3(falls.bolt.x, 0.0, falls.bolt.z);
    let seed = falls.bolt_meta.x;
    let eye = view.camera_xyz_time.xyz;

    let to_strike_xz = vec2(strike.x - eye.x, strike.z - eye.z);
    let horiz_len = max(length(to_strike_xz), 1e-3);
    let view_fwd = vec3(to_strike_xz.x / horiz_len, 0.0, to_strike_xz.y / horiz_len);
    let view_right = vec3(-view_fwd.z, 0.0, view_fwd.x);
    let flip = select(-1.0, 1.0, rain_random(vec2(0, 19), seed).x > 0.5);

    var p0: vec3<f32>;
    var p1: vec3<f32>;
    var w0: f32;
    var w1: f32;
    var b0: f32;
    var b1: f32;
    var px_floor0: f32;
    var px_floor1: f32;
    var halo_mult: f32;
    if seg < 43u {
        p0 = bolt_trunk_point(seg, strike, seed);
        p1 = bolt_trunk_point(seg + 1u, strike, seed);
        w0 = mix(0.38, 0.22, f32(seg) / 43.0);
        w1 = mix(0.38, 0.22, f32(seg + 1u) / 43.0);
        b0 = 1.0;
        b1 = 1.0;
        px_floor0 = 5.5;
        px_floor1 = 5.5;
        halo_mult = 3.2;
    } else if seg < 108u {
        let fork_idx = (seg - 43u) / 13u;
        let sub = (seg - 43u) % 13u;
        let spec = bolt_primary_fork_spec(fork_idx, strike, view_fwd, view_right, flip, seed);
        let s0 = f32(sub) / 13.0;
        let s1 = f32(sub + 1u) / 13.0;
        p0 = bolt_branch_point(fork_idx, sub, 13u, spec.origin, spec.out_dir, spec.span, spec.drop_h, 1.0, seed);
        p1 = bolt_branch_point(fork_idx, sub + 1u, 13u, spec.origin, spec.out_dir, spec.span, spec.drop_h, 1.0, seed);
        let t0 = select(0.0, pow(s0, 0.82), s0 > 1e-5);
        let t1 = select(0.0, pow(s1, 0.82), s1 > 1e-5);
        w0 = mix(0.48 * spec.trunk_w, 0.03, t0);
        w1 = mix(0.48 * spec.trunk_w, 0.03, t1);
        b0 = mix(0.76, 0.07, select(0.0, pow(s0, 0.85), s0 > 1e-5));
        b1 = mix(0.76, 0.07, select(0.0, pow(s1, 0.85), s1 > 1e-5));
        px_floor0 = mix(3.2, 1.15, t0);
        px_floor1 = mix(3.2, 1.15, t1);
        halo_mult = 2.9;
    } else {
        // Four delicate tertiary sub-twigs branching off the mid-spans of primary forks 1..4.
        let twig_idx = (seg - 108u) / 5u;
        let sub = (seg - 108u) % 5u;
        let parent_idx = min(twig_idx + 1u, 4u);
        let parent = bolt_primary_fork_spec(parent_idx, strike, view_fwd, view_right, flip, seed);
        let anchor_subs = array(4u, 5u, 5u, 4u);
        let anchor_sub = anchor_subs[min(twig_idx, 3u)];
        let origin = bolt_branch_point(
            parent_idx, anchor_sub, 13u, parent.origin, parent.out_dir, parent.span, parent.drop_h, 1.0, seed,
        );
        let th = rain_random(vec2(i32(twig_idx), 73), seed);
        let parent_side = flip * select(-1.0, 1.0, (parent_idx & 1u) == 0u);
        // Split distinctly steeper downward or further outward so twigs visibly arborize off the parent fork.
        let spread = select(0.42, 1.35, (twig_idx & 1u) == 0u);
        let out_dir = normalize(view_right * (parent_side * spread) + view_fwd * ((th.x - 0.5) * 0.45));
        let max_drop = max(origin.y - 2.5, 5.5);
        let drop_h = clamp(mix(7.5, 13.5, th.z), 6.0, max_drop);
        let span = clamp(mix(3.6, 8.2, th.y), drop_h * 0.36, drop_h * 0.72);
        let s0 = f32(sub) / 5.0;
        let s1 = f32(sub + 1u) / 5.0;
        let branch_id = 10u + twig_idx;
        p0 = bolt_branch_point(branch_id, sub, 5u, origin, out_dir, span, drop_h, 0.55, seed);
        p1 = bolt_branch_point(branch_id, sub + 1u, 5u, origin, out_dir, span, drop_h, 0.55, seed);
        let parent_s = f32(anchor_sub) / 13.0;
        let parent_t = pow(parent_s, 0.82);
        let root_w = mix(0.48 * parent.trunk_w, 0.03, parent_t) * 0.68;
        let root_b = mix(0.76, 0.07, pow(parent_s, 0.85)) * 0.72;
        let t0 = select(0.0, pow(s0, 0.80), s0 > 1e-5);
        let t1 = select(0.0, pow(s1, 0.80), s1 > 1e-5);
        w0 = mix(root_w, 0.02, t0);
        w1 = mix(root_w, 0.02, t1);
        b0 = mix(root_b, 0.04, t0);
        b1 = mix(root_b, 0.04, t1);
        px_floor0 = mix(2.0, 0.95, t0);
        px_floor1 = mix(2.0, 0.95, t1);
        halo_mult = 2.6;
    }

    let mid = 0.5 * (p0 + p1);
    let far = ahead(mid);
    if far <= 0.5 { return nothing(); }
    let along = p1 - p0;
    let seg_len = length(along);
    let along_dir = normalize(along + vec3(0.0, -1e-4, 0.0));
    let across = normalize(cross(along, mid - eye) + vec3(1e-4, 0.0, 0.0));
    let px = pixel_at(far);
    let is_end = corner.y > 0.0;
    let width = select(w0, w1, is_end);
    let bright = select(b0, b1, is_end);
    let px_floor = select(px_floor0, px_floor1, is_end);
    // Smoothly tapered trapezoid quad gives crisp core + translucent cyan-violet outer corona
    // while letting fork and tertiary tips genuinely taper down to razor hairline wisps.
    let half_w = max(width * halo_mult, px_floor * px);
    let end_cap = min(0.22 * width + 0.4 * px, 0.16 * max(seg_len, 0.1));
    let end_p = select(p0, p1, is_end);
    var drop: Drop;
    drop.world = end_p + along_dir * (end_cap * corner.y) + across * (half_w * corner.x);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(power * bright, -6.0);
    drop.light = vec3(0.0);
    drop.seed = seed;
    return drop;
}

@vertex fn drop_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) number: u32) -> Drop {
    let corner = vec2(f32(vertex & 1u), f32(vertex >> 1u)) * 2.0 - 1.0;
    if number == VEIL {
        // Hoist probe-backed ambient light to the 4 fullscreen quad vertices so `drop_fragment`
        // never evaluates 3D probe cascades per pixel.
        let probe_at = view.camera_xyz_time.xyz + vec3(0.0, 3.0, 0.0);
        var drop: Drop;
        drop.clip = vec4(corner, 0.5, 1.0);
        drop.shows = vec2(1.0, -2.0);
        drop.light = (0.65 * late_ambient(probe_at, vec3(0.0, 1.0, 0.0), 1.0)
            + 0.35 * late_ambient(probe_at, vec3(0.0, -1.0, 0.0), 1.0)) / HALF_TURN;
        drop.seed = 0u;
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

// Delicate translucent rain splash mist-spray droplets with energy-conserving subpixel fade.
fn crown(at: vec2<f32>, life: f32, seed: u32, reach: f32) -> f32 {
    var cover = 0.0;
    let base_r = 0.052 * (1.0 - 0.45 * life);
    let r = max(base_r, 0.85 * reach);
    let aa_fade = clamp(base_r / max(r, 1e-4), 0.22, 1.0);
    for (var piece = 0; piece < 5; piece++) {
        let thrown = rain_random(vec2(piece, 3), seed);
        let out = (f32(piece) - 2.0 + thrown.x - 0.5) * 0.40;
        let up = 1.75 + 1.4 * thrown.y;
        let flies = vec2(out * life * 0.92, up * life - 2.5 * life * life);
        let d = distance(at, flies) / r;
        let bead = exp(-d * d * 2.2) * (1.0 - smoothstep(0.65, 1.35, d));
        cover = max(cover, bead);
    }
    let rim = at / vec2(0.24 + 0.72 * life, 0.26 + 0.18 * life);
    let r2 = dot(rim, rim);
    let mist = exp(-r2 * 2.4) * (1.0 - smoothstep(0.55, 1.0, r2)) * (1.0 - smoothstep(0.0, 0.55, life));
    let env = smoothstep(0.0, 0.10, life) * (1.0 - smoothstep(0.45, 1.0, life));
    return max(cover * 0.58 * aa_fade, mist * 0.30) * env;
}

// Single volumetric lamp scatter sample with soft atmospheric cone & roof/shelter isolation.
fn lamp_sample(
    eye: vec3<f32>,
    way: vec3<f32>,
    t: f32,
    lamp: Lamp,
    lamp_sheltered: bool,
    is_down_cone: bool,
    fog_density: f32,
    fog_base: f32,
    eff_scale_h: f32,
    rain_w: f32,
    snow_w: f32,
    dust: f32,
    view_sigma: f32,
) -> f32 {
    let lamp_pos = lamp.at_reach.xyz;
    let reach = lamp.at_reach.w;
    let pos = eye + way * t;
    // Downward spotlight cones never illuminate above their fixture hood.
    if is_down_cone && pos.y > lamp_pos.y + 0.02 { return 0.0; }
    let pos_sheltered = kept_off(pos);
    // Outdoor streetlamp cones never bleed inside sheltered shed walls/roofs.
    if !lamp_sheltered && pos_sheltered { return 0.0; }
    // Sheltered porch lanterns/hearths stay strictly inside/under the roof shelter and below the eaves.
    if lamp_sheltered && (!pos_sheltered || pos.y > lamp_pos.y + 0.30) { return 0.0; }
    let from_lamp = pos - lamp_pos;
    let r = length(from_lamp);
    if r >= reach { return 0.0; }
    let dir_from_lamp = from_lamp / max(r, 1e-4);
    let cos_a = dot(dir_from_lamp, lamp.toward_inner.xyz);
    let outer = lamp.light_outer.w;
    var beam = 1.0;
    if outer > -1.0 {
        // Softly feathered Gaussian-like radial falloff reaches cleanly down to the yard without hard cone walls.
        let radial = clamp((cos_a - outer) / max(1.0 - outer, 1e-4), 0.0, 1.0);
        let smooth_r = radial * radial * (3.0 - 2.0 * radial);
        beam = select(0.0, pow(smooth_r, 1.85), smooth_r > 1e-5);
    }
    let hood_fade = select(1.0, 1.0 - smoothstep(lamp_pos.y - 0.14, lamp_pos.y + 0.02, pos.y), is_down_cone);
    // Outdoor cones start immediately below the hood (zero dead-gap); sheltered lanterns use `sheltered_atten` directly.
    let near_fade = select(smoothstep(0.03, 0.22, r), 1.0, lamp_sheltered);
    // Gentle cone distance decay reaches down to grass/terrace while keeping outdoor point lanterns localized.
    let dist_decay = select(exp(-r * select(0.075, 0.28, outer <= 0.01)), 1.0, lamp_sheltered);
    let ends = 1.0 - r / reach;
    let cos_lamp = dot(-dir_from_lamp, way);
    let phase_g = select(0.52, 0.30, lamp_sheltered);
    let phase_iso = select(0.22, 0.48, lamp_sheltered);
    let phase = phase_iso / (4.0 * HALF_TURN) + (1.0 - phase_iso) * hg_phase(cos_lamp, phase_g);
    // Sheltered porch lanterns/hearths cast a cozy, unmistakable warm golden mist halo clipped under the eaves.
    let roof_fade = 1.0 - smoothstep(lamp_pos.y - 0.12, lamp_pos.y + 0.30, pos.y);
    let sheltered_atten = smoothstep(0.04, 0.22, r) * exp(-r * 0.52) * roof_fade;
    let shelter_w = select(1.0, sheltered_atten, lamp_sheltered);
    let pos_h = max(pos.y - fog_base, 0.0) / eff_scale_h;
    let fog_shelter = select(select(1.0, 0.70, pos_sheltered), 0.80, lamp_sheltered);
    let pos_fog = fog_density * exp(-pos_h * (1.0 + 0.35 * pos_h)) * fog_shelter;
    let pos_precip = select(rain_w * 0.55 + snow_w * 0.65, 0.0, pos_sheltered || lamp_sheltered);
    let pos_dust = dust * select(0.65, 0.25, pos_sheltered);
    let sample_medium = max(pos_fog, max(pos_precip, pos_dust));
    let view_t = exp(-view_sigma * t);
    return beam * hood_fade * near_fade * dist_decay * ends * ends * phase * shelter_w * sample_medium * view_t;
}

// Soft depth feather for translucent airborne plumes intersecting solid geometry (piers, rocks, walls).
fn soft_particle_fade(clip: vec4<f32>, world: vec3<f32>, deep: f32, range: f32) -> f32 {
    if deep <= 1e-5 { return 1.0; }
    let uv = clip.xy * view_aux.viewport_inv_viewport.zw;
    let ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let h = view_aux.inverse_view_proj * vec4(ndc, deep, 1.0);
    if abs(h.w) <= 1e-6 { return 1.0; }
    let eye = view.camera_xyz_time.xyz;
    let scene_dist = length(h.xyz / h.w - eye);
    let drop_dist = length(world - eye);
    return smoothstep(0.0, range, scene_dist - drop_dist);
}

// Interleaved Gradient Noise (Jimenez 2014): isotropic blue-noise-like high-frequency dither.
fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

struct VeilSample {
    base_scatter: vec3<f32>,
    alpha: f32,
    shaft_scatter: vec3<f32>,
    shaft_depth: f32,
}

// Fullscreen volumetric atmosphere pass:
// 1. Height-stratified, wind-drifted volumetric fog/mist with shadow-cascade Sun shafts when sunlit,
//    and a fast 2-step analytic mist integral when overcast or at dusk/night.
// 2. Smooth, shelter-aware height-stratified amber dust/sandstorm veil.
// 3. Shelter-aware rain & blizzard distance curtains.
// 4. Tier-scaled equi-angular volumetric spotlight/lantern raymarch with roof isolation & HDR shoulder.
// 5. Localized intra-cloud sheet-lightning glow centered on the bolt origin and modulated by smooth noise.
fn veil(pixel: vec4<f32>, amb_base: vec3<f32>) -> VeilSample {
    let eye = view.camera_xyz_time.xyz;
    let sun_irr = sun_irradiance(eye + vec3(0.0, 3.0, 0.0));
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
    var shaft_scatter = vec3(0.0);
    var shaft_depth = 0.0;
    var trans = 1.0;

    // 2x2 ordered Bayer phase paired with per-quad Interleaved Gradient Noise + Golden-Ratio temporal
    // stratification: each 2x2 hardware quad samples 4 strictly stratified sub-slices per slice step,
    // which `drop_fragment` recombines via a depth-aware bilateral 2x2 quad filter in uniform flow.
    let frame_idx = u32(falls.air.z * 60.0) & 63u;
    let qx = i32(pixel.x) & 1;
    let qy = i32(pixel.y) & 1;
    let bayer_2x2 = select(
        select(0.0, 0.50, qx == 1),
        select(0.75, 0.25, qx == 1),
        qy == 1,
    );
    let quad_ign = fract(ign(floor(pixel.xy * 0.5)) + f32(frame_idx) * 0.61803399);
    let shaft_dither = bayer_2x2 + 0.25 * quad_ign;
    let lamp_dither = fract(ign(pixel.xy) + f32(frame_idx) * 0.61803399);
    let detail = falls.snow_laps.w;

    let fog_density = falls.medium.x;
    let fog_base = falls.wind_meta.z;
    let fog_scale_h = max(falls.wind_meta.w, 4.0);
    // Valley-hugging effective scale height tapers cleanly above tree crowns to avoid sky-edge halos.
    let eff_scale_h = max(fog_scale_h * 0.52, 4.5);
    let sigma_base = select(0.0, 0.003 + 0.024 * fog_density * fog_density, fog_density > 0.005);

    let has_bolt = falls.bolt.w > 0.005;
    let strike_dir_mid = normalize(vec3(falls.bolt.x - eye.x, 30.0, falls.bolt.z - eye.z));
    let strike_align = max(dot(way, strike_dir_mid), 0.0);
    // Keep distant nocturnal veil & curtain scatter deep and cool rather than self-glowing beige smog.
    let night = 1.0 - smoothstep(-0.18, -0.02, light.direction_to_light.y);
    let night_scale = mix(1.0, 0.24, night);
    let night_tint = mix(vec3(1.0), vec3(0.68, 0.78, 1.0), night);

    // A. Volumetric ground fog / valley mist: shadow-cascade Sun shafts when sunlit & clear of heavy storm decks,
    //    and a fast 2-step height-stratified analytic mist integral for overcast storms, blizzards, and dusk/night fog.
    if fog_density > 0.005 {
        let sun_dir = light.direction_to_light.xyz;
        let sun_up = smoothstep(-0.02, 0.08, sun_dir.y);
        let shafts_possible = (sun_up > 0.04) && ((falls.goes.w + falls.snow_goes.w) < 0.55);
        // Horizon-continuous sky march depth reaches 115.4 m (matching fixed quadratic slice extent)
        // along ridge tree lines and tapers cleanly higher in the sky.
        let mist_top = fog_base + eff_scale_h * 2.4;
        let sky_depth = clamp(max(mist_top - eye.y, 24.0) / max(way.y, 0.14), 24.0, 115.4);
        let march_max = select(min(far, 115.4), sky_depth, is_sky);
        let shadow_tint = vec3(0.84, 0.92, 1.06);

        let amb_in = amb_base * (0.62 * night_scale) * shadow_tint * night_tint;
        var flash_base = vec3(0.0);
        if has_bolt {
            let strike_a2 = strike_align * strike_align;
            flash_base = vec3(0.68, 0.80, 1.05) * (falls.bolt.w * 920.0 / HALF_TURN)
                * (0.22 + 0.78 * strike_a2 * sqrt(strike_align));
        }

        let roll_t = falls.air.z * 0.28;
        if shafts_possible {
            shaft_depth = march_max;
            // With 4-phase 2x2 stratified quad reconstruction each step delivers 4x effective shadow
            // resolution (36 / 44 / 48 / 64 stratified samples across Low / Med / High / Ultra).
            var steps = 9u;
            if detail == 1u {
                steps = 11u;
            } else if detail == 2u {
                steps = 12u;
            } else if detail >= 3u {
                steps = 16u;
            }

            let cos_sun = dot(way, sun_dir);
            let shaft_active = smoothstep(0.05, 0.20, fog_density) * sun_up;
            let phase_sun = 0.14 / (4.0 * HALF_TURN)
                + 0.64 * hg_phase(cos_sun, 0.72)
                + 0.22 * hg_phase(cos_sun, 0.38);
            let low_sun = 1.0 - smoothstep(0.10, 0.42, sun_dir.y);
            let shaft_tint = mix(vec3(1.06, 0.99, 0.90), vec3(1.26, 0.94, 0.60), low_sun);
            let shaft_gain = mix(1.30, 2.45, shaft_active);
            let cloud_mid = late_cloud(eye + way * min(march_max * 0.5, 40.0));
            let sun_base = sun_irr * (cloud_mid * phase_sun * shaft_gain) * shaft_tint;

            // Fixed camera-space quadratic-clustered slice planes decouple slice depths from scene
            // geometry so curved pine cones never show contour banding, pack half the slices within
            // 0.4..29 m, and early-terminate cleanly at `march_max`. Every slice — including the
            // clipped surface-boundary slice — uses 4-phase 2x2 stratified Bayer+IGN jitter staying
            // clear of exact surface depth `seg_end`, paired with a C0-continuous lagged 3-slice
            // tent filter (0.24, 0.52, 0.24 = zero extra shadow fetches) and uniform 2x2 quad
            // depth-aware reconstruction so god rays stay silky smooth with zero grain or wedges.
            let jitter = mix(0.02, 0.96, shaft_dither);
            let inv_steps = 1.0 / f32(steps);
            var has_cur = false;
            var prev_vis = 0.0;
            var cur_vis = 0.0;
            var cur_step_t = 1.0;
            var cur_base_in = vec3(0.0);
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
                // Smooth wind-drifted trigonometric mist roll (2 native sin ops instead of 4-hash rain_noise
                // per slice) keeps valley fog visibly drifting while saving ~20% GPU cost per slice.
                let drift = pos.xz - falls.air.xy * 0.75 + vec2(pos.y * 0.35 + roll_t * 0.4, -pos.y * 0.25);
                let wp = drift * 0.14 + vec2(roll_t * 0.28, -pos.y * 0.16);
                let wisp = 0.5 + 0.30 * sin(wp.x + 0.65 * sin(wp.y * 1.17))
                    + 0.20 * sin(wp.y * 1.43 - 0.55 * cos(wp.x * 0.89));
                let local_sigma = sigma_base * h_falloff * (0.62 + 0.76 * wisp);
                if local_sigma < 1e-5 { continue; }
                let d_tau = local_sigma * dt;
                let step_t = exp(-d_tau);
                // Single shadow-cascade visibility tap per fixed slice (hoisted irradiance + cloud).
                let shaft_range = mix(1.0, 0.42, smoothstep(45.0, 100.0, t));
                let next_vis = late_point_seen(pos) * shaft_range;
                var flash_in = vec3(0.0);
                if has_bolt {
                    let d_strike = length(pos.xz - falls.bolt.xz);
                    let flash_prox = 1.0 / (1.0 + d_strike * d_strike / 900.0);
                    flash_in = flash_base * (0.25 + 0.75 * flash_prox);
                }
                let next_base_in = amb_in + flash_in;
                if has_cur {
                    // Scale forward tent weight by clipped slice fraction so crossing a fixed slice
                    // sphere transitions C0-continuously without stamping a step onto surfaces.
                    let w_next = 0.24 * clamp(dt / max(t1 - t0, 1e-4), 0.0, 1.0);
                    let vis_filt = 0.24 * prev_vis + (0.76 - w_next) * cur_vis + w_next * next_vis;
                    let step_weight = trans * (1.0 - cur_step_t);
                    scatter_sum += step_weight * cur_base_in;
                    shaft_scatter += step_weight * (sun_base * vis_filt);
                    trans *= cur_step_t;
                    prev_vis = cur_vis;
                    cur_vis = next_vis;
                    cur_step_t = step_t;
                    cur_base_in = next_base_in;
                    if trans < 0.02 {
                        has_cur = false;
                        break;
                    }
                } else {
                    prev_vis = next_vis;
                    cur_vis = next_vis;
                    cur_step_t = step_t;
                    cur_base_in = next_base_in;
                    has_cur = true;
                }
            }
            if has_cur {
                let vis_filt = 0.24 * prev_vis + 0.76 * cur_vis;
                let step_weight = trans * (1.0 - cur_step_t);
                scatter_sum += step_weight * cur_base_in;
                shaft_scatter += step_weight * (sun_base * vis_filt);
                trans *= cur_step_t;
            }
        } else {
            // Fast 2-step height-stratified analytic mist integral with zero shadow-cascade fetches.
            // Weights (0.62, 0.38) at nodes (0.33, 0.78) integrate linear profiles exactly and match the
            // full raymarch's mean optical depth (0.71 + 0.58 * 0.5 == 1.00).
            for (var k = 0u; k < 2u; k++) {
                let frac_t = select(0.33, 0.78, k == 1u);
                let frac_dt = select(0.62, 0.38, k == 1u);
                let pos = eye + way * (frac_t * march_max);
                let height_above = max(pos.y - fog_base, 0.0);
                let h_norm = height_above / eff_scale_h;
                let h_falloff = exp(-h_norm * (1.0 + 0.35 * h_norm));
                let drift = pos.xz - falls.air.xy * 0.75 + vec2(pos.y * 0.35 + roll_t * 0.4, -pos.y * 0.25);
                let wisp = rain_noise(drift * 0.065 + vec2(roll_t * 0.14, -pos.y * 0.08));
                let local_sigma = sigma_base * h_falloff * (0.71 + 0.58 * wisp);
                let step_t = exp(-local_sigma * (frac_dt * march_max));
                var flash_in = vec3(0.0);
                if has_bolt {
                    let d_strike = length(pos.xz - falls.bolt.xz);
                    let flash_prox = 1.0 / (1.0 + d_strike * d_strike / 900.0);
                    flash_in = flash_base * (0.25 + 0.75 * flash_prox);
                }
                scatter_sum += trans * (amb_in + flash_in) * (1.0 - step_t);
                trans *= step_t;
            }
        }
    }

    // B. Wind-driven dust / sandstorm ochre veil (smooth height-stratified & shelter-aware; no binary shadow slabs).
    let dust = falls.medium.y;
    if dust > 0.01 && trans > 0.02 {
        let dust_near = 16.0;
        let dust_cap = min(far, 220.0);
        var dust_through = 0.0;
        for (var step = 0; step < 4; step++) {
            let start = dust_near * f32(step) / 4.0;
            let seg_len = clamp(min(dust_cap, dust_near) - start, 0.0, dust_near / 4.0);
            if seg_len > 0.0 && !kept_off(eye + way * (start + 0.5 * seg_len)) {
                dust_through += seg_len;
            }
        }
        let dust_beyond = max(dust_cap - dust_near, 0.0);
        let dust_dist = dust_through + dust_beyond;
        if dust_dist > 1e-4 {
            let dust_h = 26.0;
            let h0 = max(eye.y + 1.0, 0.0) / dust_h;
            let h1 = max(eye.y + way.y * dust_cap + 1.0, 0.0) / dust_h;
            let dh = h1 - h0;
            let h_fac = select(0.5 * (exp(-h0) + exp(-h1)), (exp(-h0) - exp(-h1)) / dh, abs(dh) > 1e-3);
            let mid_p = eye + way * (0.45 * dust_cap);
            let gust1 = rain_noise((mid_p.xz - falls.air.xy * 0.85) * 0.045);
            let gust2 = rain_noise((mid_p.xz - falls.air.xy * 1.25) * 0.11 + vec2(4.2, 9.1));
            let dust_tau = (0.004 + 0.020 * dust * dust) * dust_dist * h_fac * (0.55 + 0.55 * gust1 + 0.35 * gust2);
            let dust_t = exp(-dust_tau);
            let cos_sun = dot(way, light.direction_to_light.xyz);
            let dust_phase = 0.30 / (4.0 * HALF_TURN) + 0.70 * hg_phase(cos_sun, 0.45);
            let dust_tint = vec3(0.86, 0.62, 0.36);
            let dust_sun = sun_irr * (1.0 - 0.72 * falls.goes.w) * dust_phase * 0.48;
            scatter_sum += trans * (amb_base * 0.85 + dust_sun) * dust_tint * (1.0 - dust_t);
            trans *= dust_t;
        }
    }

    // C. Rain & blizzard distance curtains (shelter-aware near camera, localized lightning fill).
    let rain_w = falls.goes.w;
    let snow_w = falls.snow_goes.w;
    let wind_bliz = smoothstep(7.0, 17.0, length(falls.wind_meta.xy));
    let snow_veil = (0.0075 + 0.0115 * snow_w * wind_bliz) * snow_w;
    let hides = VEIL_HIDES * rain_w + snow_veil;
    if hides > 1e-5 && trans > 0.02 {
        let bliz_factor = clamp(snow_w * wind_bliz, 0.0, 1.0);
        let curtain_far = min(far, mix(110.0, 175.0, bliz_factor));
        var falls_through = 0.0;
        for (var step = 0; step < 4; step++) {
            let start = VEIL_NEAR * f32(step) / 4.0;
            let long = clamp(curtain_far - start, 0.0, VEIL_NEAR / 4.0);
            if long > 0.0 && !kept_off(eye + way * (start + 0.5 * long)) { falls_through += long; }
        }
        let beyond = max(curtain_far - VEIL_NEAR, 0.0);
        falls_through += beyond / (1.0 + beyond * max(way.y, 0.0) / VEIL_HIGH);
        let near_curtain = rain_noise(((eye + way * min(curtain_far, 40.0)).xz - falls.air.xy) / 14.0);
        let far_curtain = rain_noise(((eye + way * curtain_far).xz - falls.air.xy) / 37.0);
        let precip_t = exp(-hides * falls_through * (0.55 + 0.4 * near_curtain + 0.5 * far_curtain));
        let at = eye + way * min(far, VEIL_NEAR);
        let curtain_amb = amb_base * night_scale * night_tint;
        let sun_a = max(dot(way, light.direction_to_light.xyz), 0.0);
        let sun_a2 = sun_a * sun_a;
        let curtain_sun = sun_irr * (late_point_seen(at) * late_cloud(at))
            * (0.04 + 0.35 * sun_a2 * sun_a2 * sun_a2)
            * (1.0 - 0.85 * rain_w) / HALF_TURN;
        let curtain_flash = vec3(0.68, 0.80, 1.05) * (falls.bolt.w * 850.0 / HALF_TURN)
            * (0.18 + 0.82 * strike_align * strike_align * strike_align);
        let tint = mix(vec3(0.92, 0.95, 1.0), vec3(0.90, 0.94, 1.0), clamp(snow_w, 0.0, 1.0));
        let curtain_gain = mix(0.82, 1.08, bliz_factor);
        scatter_sum += trans * curtain_gain * (curtain_amb + curtain_sun + curtain_flash) * tint * (1.0 - precip_t);
        trans *= precip_t;
    }

    // D. Tier-scaled equi-angular volumetric cone raymarch per active lamp with roof isolation & HDR shoulder.
    let has_lamp_medium = fog_density > 0.005 || dust > 0.01 || hides > 1e-5;
    if has_lamp_medium && falls.laps.w > 0u {
        let view_sigma = sigma_base * 0.65 + hides + 0.012 * dust;
        var lamp_glow = vec3(0.0);
        for (var index = 0u; index < falls.laps.w; index++) {
            var lamp = falls.lamps[index];
            let raw_pos = lamp.at_reach.xyz;
            let reach = lamp.at_reach.w;
            let cos_o = lamp.light_outer.w;
            let is_down_cone = cos_o > 0.01 && lamp.toward_inner.y < -0.3;
            // Downward streetlamp cone lights sit ~0.24 m below their glowing globe for shadow maps;
            // anchoring the volumetric cone apex 0.22 m higher along -lamp_dir lets the golden beam
            // emerge seamlessly right from the bottom of the glowing bulb with zero dark dead-gap.
            let lamp_pos = select(raw_pos, raw_pos - lamp.toward_inner.xyz * 0.22, is_down_cone);
            lamp.at_reach = vec4(lamp_pos, reach);
            let oc = eye - lamp_pos;
            let b = dot(oc, way);
            let oc2 = dot(oc, oc);
            let disc = b * b - (oc2 - reach * reach);
            if disc <= 0.0 { continue; }
            let root = sqrt(disc);
            var t_enter = max(-b - root, 0.0);
            var t_exit = min(-b + root, far);
            if t_exit <= t_enter { continue; }

            // Analytically clip [t_enter, t_exit] to the spotlight cone when outer angle < 180 deg.
            if cos_o > 0.01 {
                let lamp_dir = lamp.toward_inner.xyz;
                let d_w = dot(way, lamp_dir);
                let d_o = dot(oc, lamp_dir);
                if abs(d_w) < 1e-5 {
                    if d_o < 0.0 { continue; }
                } else {
                    let t_plane = -d_o / d_w;
                    if d_w > 0.0 {
                        t_enter = max(t_enter, t_plane);
                    } else {
                        t_exit = min(t_exit, t_plane);
                    }
                }
                if t_exit <= t_enter { continue; }
                let c2 = cos_o * cos_o;
                let qa = d_w * d_w - c2;
                let hb = d_o * d_w - c2 * b;
                let qc = d_o * d_o - c2 * oc2;
                if qa < -1e-5 {
                    let q_disc = hb * hb - qa * qc;
                    if q_disc <= 0.0 { continue; }
                    let qs = sqrt(q_disc);
                    t_enter = max(t_enter, (-hb + qs) / qa);
                    t_exit = min(t_exit, (-hb - qs) / qa);
                } else if qa > 1e-5 {
                    let q_disc = max(hb * hb - qa * qc, 0.0);
                    let qs = sqrt(q_disc);
                    if d_w > 0.0 {
                        t_enter = max(t_enter, (-hb + qs) / qa);
                    } else {
                        t_exit = min(t_exit, (-hb - qs) / qa);
                    }
                } else if abs(hb) > 1e-5 {
                    let r_lin = -0.5 * qc / hb;
                    if hb > 0.0 {
                        t_enter = max(t_enter, r_lin);
                    } else {
                        t_exit = min(t_exit, r_lin);
                    }
                } else if qc < 0.0 {
                    continue;
                }
                if t_exit <= t_enter { continue; }
            }

            // Detect true roof/eave shelter (spans >= 0.35 m along both X and Z) so thin streetlamp
            // fixture arms and gate crossbars never misclassify outdoor lamps as sheltered porch lanterns.
            let roof_x = kept_off(raw_pos + vec3(0.35, 0.0, 0.0)) || kept_off(raw_pos - vec3(0.35, 0.0, 0.0));
            let roof_z = kept_off(raw_pos + vec3(0.0, 0.0, 0.35)) || kept_off(raw_pos - vec3(0.0, 0.0, 0.35));
            let lamp_sheltered = !is_down_cone && kept_off(raw_pos) && roof_x && roof_z;
            if is_down_cone || lamp_sheltered {
                let max_y = lamp_pos.y + select(0.30, 0.02, is_down_cone);
                if abs(way.y) < 1e-5 {
                    if eye.y > max_y { continue; }
                } else {
                    let t_cap = (max_y - eye.y) / way.y;
                    if way.y > 0.0 {
                        t_exit = min(t_exit, t_cap);
                    } else {
                        t_enter = max(t_enter, t_cap);
                    }
                }
                if t_exit <= t_enter { continue; }
            }

            // Equi-angular sampling over [t_enter, t_exit] cancels 1/(r^2 + r0^2) singularity cleanly.
            // A softer core on downward cones keeps the lower beam lush down to the yard, while a tighter
            // fixture core on sheltered lanterns concentrates a cozy golden halo right around the bulb
            // without creating a horizontal cutoff band across back walls.
            let t_mid = -b;
            let core_r2 = select(select(0.16, 0.50, is_down_cone), 0.06, lamp_sheltered);
            let d_perp = sqrt(max(oc2 - b * b, 0.0) + core_r2);
            let theta_a = atan((t_enter - t_mid) / d_perp);
            let theta_b = atan((t_exit - t_mid) / d_perp);
            let theta_span = theta_b - theta_a;
            if theta_span <= 1e-5 { continue; }

            var lamp_steps = 2u;
            if detail == 1u {
                lamp_steps = 5u;
            } else if detail == 2u {
                lamp_steps = 7u;
            } else if detail >= 3u {
                lamp_steps = 9u;
            }
            let d_theta = theta_span / f32(lamp_steps);
            let soft_jitter = mix(0.32, 0.68, lamp_dither);
            var sum = 0.0;
            for (var s = 0u; s < lamp_steps; s++) {
                let theta = theta_a + (f32(s) + soft_jitter) * d_theta;
                let t = clamp(t_mid + d_perp * tan(theta), t_enter, t_exit);
                sum += lamp_sample(
                    eye, way, t, lamp, lamp_sheltered, is_down_cone,
                    fog_density, fog_base, eff_scale_h, rain_w, snow_w, dust, view_sigma,
                );
            }
            let lamp_gain = select(select(0.45, 0.65, is_down_cone), 1.15, lamp_sheltered);
            lamp_glow += lamp.light_outer.rgb * (sum * (d_theta / d_perp) * lamp_gain);
        }
        // Color-preserving HDR shoulder keeps intense fog cones luminous & translucent, never solid white.
        let peak = max(lamp_glow.r, max(lamp_glow.g, lamp_glow.b));
        lamp_glow *= 1.0 / (1.0 + peak * 0.28);
        scatter_sum += lamp_glow;
    }

    // E. Localized cloud-base intra-cloud flash (y = 115 m) & ground-strike impact plasma glow (y = 0..8 m).
    if falls.bolt.w > 0.005 {
        let horiz = length(vec2(falls.bolt.x - eye.x, falls.bolt.z - eye.z));
        let origin_dir = normalize(vec3(falls.bolt.x - eye.x, max(115.0 - eye.y, 18.0), falls.bolt.z - eye.z));
        let strike_sky_dir = normalize(vec3(falls.bolt.x - eye.x, clamp(horiz * 0.85, 28.0, 115.0), falls.bolt.z - eye.z));
        let align_origin = max(dot(way, origin_dir), 0.0);
        let align_sky = max(dot(way, strike_sky_dir), 0.0);
        let ao2 = align_origin * align_origin;
        let ao4 = ao2 * ao2;
        let ao8 = ao4 * ao4;
        let as2 = align_sky * align_sky;
        let as6 = as2 * as2 * as2;
        let sky_mask = select(0.10, 1.0, is_sky) * smoothstep(0.02, 0.24, way.y);
        let cloud_uv = way.xz / max(way.y, 0.18) + falls.air.xy * 0.004;
        let n1 = rain_noise(cloud_uv * 2.6 + vec2(3.1, 7.4));
        let n2 = rain_noise(cloud_uv * 6.4 - vec2(falls.air.z * 0.08, 2.3));
        let n3 = rain_noise(cloud_uv * 13.5 + vec2(11.2, 5.7));
        let cloud_wisp = 0.45 + 0.55 * (0.50 * n1 + 0.32 * n2 + 0.18 * n3);
        let flash_energy = ao8 * 1650.0 + as6 * 360.0;
        let sheet = falls.bolt.w * sky_mask * cloud_wisp;
        scatter_sum += vec3(0.56, 0.72, 1.04) * (sheet * flash_energy / HALF_TURN);

        if falls.bolt_meta.y != 0u {
            let impact_pos = vec3(falls.bolt.x, 2.5, falls.bolt.z);
            let to_impact = impact_pos - eye;
            let impact_dist = length(to_impact);
            let ground_dir = to_impact / max(impact_dist, 1e-3);
            let align_ground = max(dot(way, ground_dir), 0.0);
            let ag2 = align_ground * align_ground;
            let ag4 = ag2 * ag2;
            let ag8 = ag4 * ag4;
            let ag16 = ag8 * ag8;
            let t_hit = clamp(dot(to_impact, way), 0.0, far);
            let hit_y = eye.y + way.y * t_hit;
            let ground_band = smoothstep(-3.0, 0.2, hit_y) * (1.0 - smoothstep(4.5, 9.0, hit_y));
            let unblocked = smoothstep(impact_dist - 12.0, impact_dist - 2.0, far);
            let impact_glow = falls.bolt.w * ag16 * 650.0 * ground_band * unblocked;
            scatter_sum += vec3(0.76, 0.88, 1.0) * (impact_glow / HALF_TURN);
        }
    }

    return VeilSample(scatter_sum, clamp(1.0 - trans, 0.0, 1.0), shaft_scatter, shaft_depth);
}

// Wind-sheared organic wisp mask for ground-skimming sand streamers and blizzard spindrift plumes.
fn wind_wisp(local: vec2<f32>, world: vec3<f32>, seed: u32, lo: f32, hi: f32) -> f32 {
    let lx = local.x;
    let ly = local.y;
    let seed_a = f32(seed & 63u) * 0.37;
    let seed_b = f32((seed >> 6u) & 63u) * 0.53;
    let wisp_n = rain_noise(
        vec2(lx * 1.45 - falls.air.z * 0.45 + seed_a, ly * 2.6 + seed_b) + world.xz * 0.65,
    );
    let wisp_detail = rain_noise(
        vec2(lx * 3.4 - falls.air.z * 0.95 + wisp_n * 1.6 + seed_b, ly * 5.2 - wisp_n * 0.9 + seed_a)
            + world.xz * 1.35,
    );
    let curl = (wisp_n - 0.5) * 0.52 + 0.16 * sin(lx * 3.4 + seed_a);
    let ly_torn = ly + curl;
    let trail_taper = smoothstep(-1.0, -0.35, lx) * (1.0 - smoothstep(0.15, 1.0, lx));
    let edge_y = (1.0 - smoothstep(0.28, 0.96, abs(ly_torn))) * (1.0 - smoothstep(0.65, 1.0, abs(ly)));
    let soft = exp(-(lx * lx * 1.45 + ly_torn * ly_torn * 2.8)) * trail_taper * edge_y;
    return soft * smoothstep(lo, hi, 0.52 * wisp_n + 0.48 * wisp_detail);
}

@fragment fn drop_fragment(drop: Drop) -> Output {
    let reach = max(length(dpdx(drop.local)), length(dpdy(drop.local)));
    let mode = drop.shows.y;
    let is_veil = (mode < -1.5) && (mode > -2.5);
    var veiled = VeilSample(vec3(0.0), 0.0, vec3(0.0), 0.0);
    if is_veil {
        veiled = veil(drop.clip, drop.light);
    }
    // Evaluate all 2x2 quad derivatives in strictly uniform control flow (Metal & WebGPU safe)
    // to reconstruct all 4 stratified Bayer+IGN sub-slice lanes with bilateral depth gating.
    let quad_x = i32(drop.clip.x) & 1;
    let quad_y = i32(drop.clip.y) & 1;
    let sx = select(1.0, -1.0, quad_x == 1);
    let sy = select(1.0, -1.0, quad_y == 1);
    let s00 = veiled.shaft_scatter;
    let d00 = veiled.shaft_depth;
    let s_x = s00 + sx * dpdxFine(s00);
    let d_x = d00 + sx * dpdxFine(d00);
    let s_y = s00 + sy * dpdyFine(s00);
    let d_y = d00 + sy * dpdyFine(d00);
    let s_xy = s_x + sy * dpdyFine(s_x);
    let d_xy = d_x + sy * dpdyFine(d_x);
    if is_veil {
        var shafts = s00;
        if d00 > 0.0 {
            // Thresholds (0.12..0.35) preserve full 4-lane averaging across curved grazing pine cones
            // and sloped cliffs while strictly rejecting foreground-to-sky/background silhouette jumps.
            let wx = select(
                0.0,
                1.0 - smoothstep(0.12, 0.35, abs(d00 - d_x) / max(min(d00, d_x), 1.0)),
                d_x > 0.0,
            );
            let wy = select(
                0.0,
                1.0 - smoothstep(0.12, 0.35, abs(d00 - d_y) / max(min(d00, d_y), 1.0)),
                d_y > 0.0,
            );
            let wxy = select(
                0.0,
                1.0 - smoothstep(0.12, 0.35, abs(d00 - d_xy) / max(min(d00, d_xy), 1.0)),
                d_xy > 0.0,
            );
            shafts = (s00 + s_x * wx + s_y * wy + s_xy * wxy) / (1.0 + wx + wy + wxy);
        }
        let scatter = veiled.base_scatter + shafts;
        return Output(vec4(scatter * scene_storage_scale(), veiled.alpha), vec4(0.0), vec4(0.0));
    }

    let deep = textureLoad(scene_depth, vec2<i32>(drop.clip.xy), 0);
    if deep > drop.clip.z { discard; }

    // Branching HDR lightning bolt: razor-crisp hot white core + saturated electric cyan-violet corona.
    if mode < -5.5 {
        let across = abs(drop.local.x);
        let edge_zero = 1.0 - smoothstep(0.62, 1.0, across);
        let core_outer = max(0.068, 0.018 + 0.72 * reach);
        let core_atten = clamp(0.068 / core_outer, 0.22, 1.0);
        let core = (1.0 - smoothstep(0.018, core_outer, across)) * core_atten;
        let inner_halo = exp(-across * 9.5) * edge_zero;
        let outer_bloom = exp(-across * 3.2) * edge_zero;
        let intensity = drop.shows.x;
        let cover = clamp(core + inner_halo * 0.16 + outer_bloom * 0.045, 0.0, 1.0) * intensity;
        if (cover < 0.002) && (outer_bloom * intensity < 0.002) { discard; }
        let hdr = (vec3(1.0, 0.99, 1.0) * (core * 28000.0)
            + vec3(0.10, 0.58, 1.0) * (inner_halo * 3200.0)
            + vec3(0.24, 0.26, 1.0) * (outer_bloom * 1150.0)) * intensity;
        let react = clamp(core + inner_halo * 0.50 + outer_bloom * 0.30, 0.0, 1.0) * intensity;
        return Output(vec4(hdr * scene_storage_scale(), cover), vec4(0.0), vec4(react, 0.0, 0.0, react));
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
        let lit = drop.light * leaf_albedo * vein;
        let air = late_air(drop.world, drop.clip);
        let colour = (lit * air.transmission + air.scatter) * scene_storage_scale();
        return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
    }

    // Saltating sand & dust wisps with wind-torn filament silhouette & soft depth feathering.
    if mode < -3.5 {
        var cover = wind_wisp(drop.local, drop.world, drop.seed, 0.24, 0.84) * drop.shows.x;
        if cover < 0.004 { discard; }
        cover *= soft_particle_fade(drop.clip, drop.world, deep, 0.45);
        if cover < 0.004 { discard; }
        let sand_tint = vec3(0.84, 0.60, 0.35);
        let air = late_air(drop.world, drop.clip);
        let colour = (drop.light * sand_tint * air.transmission + air.scatter) * scene_storage_scale();
        return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
    }

    // Snowflake (-3.0) or turbulent ground spindrift plume (-3.25) with crisp cool-white tint.
    if mode < -2.5 {
        var cover: f32;
        if mode < -3.15 {
            cover = wind_wisp(drop.local, drop.world, drop.seed, 0.22, 0.82) * drop.shows.x;
        } else {
            let r2 = dot(drop.local, drop.local);
            let flake = exp(-r2 * 2.6) * (1.0 - smoothstep(0.55, 1.0, r2));
            cover = flake * drop.shows.x;
        }
        if cover < 0.004 { discard; }
        cover *= soft_particle_fade(drop.clip, drop.world, deep, 0.45);
        if cover < 0.004 { discard; }
        let snow_tint = vec3(0.92, 0.96, 1.04);
        let air = late_air(drop.world, drop.clip);
        let colour = (drop.light * snow_tint * air.transmission + air.scatter) * scene_storage_scale();
        return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
    }

    // Rain splash crown, eave drip teardrop, or falling rain streak.
    var cover: f32;
    var glint = 1.0;
    if mode >= 0.0 {
        if drop.local.y < 0.0 { discard; }
        cover = crown(drop.local, mode, drop.seed, 0.6 * reach);
    } else if mode > -0.75 {
        // Delicate translucent eave teardrop: rounded glistening head near local.y = -0.45 + faint upward tail.
        let x = drop.local.x;
        let y = drop.local.y;
        let head_d = length(vec2(x, (y + 0.45) / 0.38));
        let head = exp(-head_d * head_d * 2.1) * (1.0 - smoothstep(0.55, 1.0, head_d));
        let tail_t = clamp((y + 0.45) / 1.40, 0.0, 1.0);
        let tail_w = mix(0.68, 0.14, pow(tail_t, 0.75));
        let tail_x = 1.0 - smoothstep(0.18, 1.0, abs(x) / tail_w);
        let tail = 0.25 * tail_x * smoothstep(-0.55, -0.22, y) * (1.0 - smoothstep(0.05, 0.96, tail_t));
        cover = max(head, tail);
        glint = 1.0 + 0.32 * exp(-head_d * head_d * 8.0);
    } else {
        let edge = 1.0 - smoothstep(0.20, 1.0, abs(drop.local.x));
        cover = edge * smoothstep(-1.0, -0.2, -drop.local.y) * (1.0 - smoothstep(0.88, 1.0, abs(drop.local.y)));
    }
    cover *= drop.shows.x;
    if cover < 0.003 { discard; }
    let air = late_air(drop.world, drop.clip);
    let colour = (drop.light * glint * air.transmission + air.scatter) * scene_storage_scale();
    return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
}
