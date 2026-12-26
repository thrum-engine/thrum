// Unified airborne weather pass:
// - Volumetric height-stratified ground fog/mist with shadow-cascade Sun shafts & lamp cones
// - Rain streaks, impact splashes, roof/eave drip droplets, and distance rain curtains
// - Falling fluttering snowflakes and wind-blown ground spindrift plumes
// - Wind-driven saltating ground sand, billowing amber dust veils, and 3D tumbling leaves
// - Branching HDR cloud-to-ground lightning bolts and sheet-lightning cloud glow

struct Lamp { at_reach: vec4<f32>, light_outer: vec4<f32>, toward_inner: vec4<f32> }
struct Falling {
    goes: vec4<f32>,
    snow_goes: vec4<f32>,
    boxes: array<vec4<f32>, 3>,
    snow_boxes: array<vec4<f32>, 3>,
    laps: vec4<u32>,
    snow_laps: vec4<u32>,
    air: vec4<f32>,
    medium: vec4<f32>,
    wind_meta: vec4<f32>,
    bolt: vec4<f32>,
    bolt_meta: vec4<u32>,
    lamps: array<Lamp, 8>,
}
@group(2) @binding(0) var scene_depth: texture_depth_2d;
@group(3) @binding(0) var<uniform> falls: Falling;

const HALF_TURN: f32 = 3.14159265;
const BOX_DROPS: u32 = 16384u;
const SPLASHES: u32 = 49152u;
const VEIL: u32 = 65536u;
const SNOW_FIRST: u32 = 65537u;
const SNOW_BOX: u32 = 16384u;
const SPINDRIFT: u32 = 114689u;
const SAND_FIRST: u32 = 118785u;
const LEAVES_FIRST: u32 = 126977u;
const BOLT_FIRST: u32 = 131073u;

const VEIL_HIDES: f32 = 0.0085;
const VEIL_NEAR: f32 = 30.0;
const VEIL_HIGH: f32 = 70.0;
const SPLASH_SIDE: f32 = 18.0;
const SPLASH_LIFE: f32 = 0.2;
const SPLASH_SIZE: f32 = 0.1;

struct Drop {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) local: vec2<f32>,
    // shows.x = opacity/intensity; shows.y = mode/age:
    // >= 0: splash age; -1: rain streak; -2: fullscreen veil; -3: snow/spindrift;
    // -4: sand/dust; -5: leaf; -6: HDR lightning bolt.
    @location(2) shows: vec2<f32>,
    @location(3) @interpolate(flat) light: vec3<f32>,
    @location(4) @interpolate(flat) seed: u32,
}

struct Output {
    @location(0) colour: vec4<f32>,
    @location(1) motion: vec4<f32>,
    @location(2) reactive: vec4<f32>,
}

fn ahead(at: vec3<f32>) -> f32 {
    let m = view.unjittered_view_proj;
    return dot(vec4(m[0].w, m[1].w, m[2].w, m[3].w), vec4(at, 1.0));
}

fn pixel_at(far: f32) -> f32 {
    let m = view.unjittered_view_proj;
    return 2.0 * max(far, 0.0) * falls.air.w / length(vec3(m[0].y, m[1].y, m[2].y));
}

fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.02);
    return (1.0 - g2) / (4.0 * HALF_TURN * pow(denom, 1.5));
}

fn sky_light(at: vec3<f32>) -> vec3<f32> {
    let from_eye = normalize(at - view.camera_xyz_time.xyz);
    let sky = 0.62 * late_ambient(at, vec3(0.0, 1.0, 0.0), 1.0) + 0.38 * late_ambient(at, vec3(0.0, -1.0, 0.0), 1.0);
    let sun = max(dot(from_eye, light.direction_to_light.xyz), 0.0);
    let through = sun_irradiance(at) * (0.06 + 0.5 * pow(sun, 6.0)) * (1.0 - 0.85 * falls.goes.w);
    // Lightning flashes illuminate falling raindrops, snowflakes, and curtains immediately.
    let flash = vec3(0.75, 0.88, 1.08) * (falls.bolt.w * 28000.0);
    return (sky + through + flash) / HALF_TURN;
}

fn lamp_light(at: vec3<f32>) -> vec3<f32> {
    let from_eye = normalize(at - view.camera_xyz_time.xyz);
    var sum = vec3(0.0);
    for (var index = 0u; index < falls.laps.w; index++) {
        let lamp = falls.lamps[index];
        let to = lamp.at_reach.xyz - at;
        let far = dot(to, to);
        let reach = lamp.at_reach.w * lamp.at_reach.w;
        if far >= reach { continue; }
        let way = to / sqrt(max(far, 1e-6));
        let beam = clamp((dot(-way, lamp.toward_inner.xyz) - lamp.light_outer.w)
            / max(lamp.toward_inner.w - lamp.light_outer.w, 1e-4), 0.0, 1.0);
        let near = 1.0 - (far / reach) * (far / reach);
        let ahead_of = max(dot(from_eye, way), 0.0);
        sum += lamp.light_outer.rgb * (beam * beam * near * near / (far + 0.08))
            * (0.25 + 1.1 * ahead_of * ahead_of * ahead_of);
    }
    return sum / HALF_TURN;
}

fn kept_off(at: vec3<f32>) -> bool {
    let metrics = shadows.rain_metrics;
    if metrics.x <= 0.0 || distance(at, shadows.eye.xyz) >= metrics.x { return false; }
    let p = (shadows.rain_view_proj * vec4(at, 1.0)).xyz;
    let texel = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE);
    return rain_depth(vec2<i32>(floor(texel))) > p.z;
}

// Project an (x, z) place onto the highest exposed surface in the precipitation height map.
fn surface_under(over: vec3<f32>) -> vec4<f32> {
    let metrics = shadows.rain_metrics;
    if metrics.x <= 0.0 { return vec4(over, 0.0); }
    let p = (shadows.rain_view_proj * vec4(over, 1.0)).xyz;
    let texel = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE);
    let lands = rain_depth(vec2<i32>(floor(texel)));
    if lands <= 0.0 || lands >= 1.0 { return vec4(over, 0.0); }
    let at = over + shadows.rain_from.xyz * ((lands - p.z) / metrics.z);
    return vec4(at, 1.0);
}

fn nothing() -> Drop {
    var none: Drop;
    none.clip = vec4(2.0, 2.0, 2.0, 1.0);
    return none;
}

fn streak(corner: vec2<f32>, number: u32) -> Drop {
    let kind = number / BOX_DROPS;
    let side = falls.boxes[kind].w;
    let eye = view.camera_xyz_time.xyz;
    let cell = vec2(i32(number), i32(kind));
    let high = rain_random(cell, 1u).x * side + falls.boxes[kind].y;
    let lap = falls.laps[kind] + u32(floor(high / side) + 8.0);
    let place = rain_random(cell, 2u + lap);
    let flat_at = place.xy * side + falls.boxes[kind].xz;
    let within = vec3(flat_at.x, high, flat_at.y);
    let away = within - side * floor(within / side) - 0.5 * side;
    let middle = eye + away;
    let curtain = rain_noise((middle.xz - falls.air.xy) / 9.0);
    if place.z > falls.goes.w * (0.45 + 1.1 * curtain) { return nothing(); }
    let speed = length(falls.goes.xyz);
    let way = falls.goes.xyz / max(speed, 1e-4);
    let far = ahead(middle);
    if far <= 0.05 || kept_off(middle) { return nothing(); }
    let long = array(0.32, 0.55, 1.5)[kind];
    let wide = array(0.0022, 0.0045, 0.024)[kind];
    let dense = array(0.62, 0.5, 0.16)[kind];
    let off = length(away);
    var shows = dense * smoothstep(0.5 * side, 0.36 * side, off);
    if kind > 0u { shows *= smoothstep(0.32, 0.5, off / falls.boxes[kind - 1u].w); }
    shows *= smoothstep(0.25, 0.9, far);
    let least = 0.55 * pixel_at(far);
    let half_wide = max(0.5 * wide, least);
    shows *= 0.5 * wide / half_wide;
    if shows < 0.004 { return nothing(); }
    let across = normalize(cross(way, middle - eye));
    var drop: Drop;
    drop.world = middle + way * (0.5 * long * corner.y) + across * (half_wide * corner.x);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -1.0);
    drop.light = lamp_light(middle);
    return drop;
}

fn splash(corner: vec2<f32>, number: u32) -> Drop {
    let cell = vec2(i32(number), 9);
    let clock = falls.air.z / SPLASH_LIFE + rain_random(cell, 1u).x;
    let life = fract(clock);
    let place = rain_random(cell, 2u + u32(clock));
    if place.z > 0.1 + 0.9 * falls.goes.w { return nothing(); }
    let eye = view.camera_xyz_time.xyz;
    let flat_at = place.xy - eye.xz / SPLASH_SIDE;
    let away = (flat_at - floor(flat_at) - 0.5) * SPLASH_SIDE;
    let over = vec3(eye.x + away.x, eye.y, eye.z + away.y);
    let metrics = shadows.rain_metrics;
    let p = (shadows.rain_view_proj * vec4(over, 1.0)).xyz;
    let texel = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE);
    let ti = vec2<i32>(floor(texel));
    let lands = rain_depth(ti);
    if metrics.x <= 0.0 || lands <= 0.0 || lands >= 1.0 { return nothing(); }
    // Detect roof eave edges where depth jumps down sharply beside an overhang: emit dripping streams!
    let step_eave = max(
        max(lands - rain_depth(ti + vec2(2, 0)), lands - rain_depth(ti - vec2(2, 0))),
        max(lands - rain_depth(ti + vec2(0, 2)), lands - rain_depth(ti - vec2(0, 2))),
    ) / max(metrics.z, 1e-4);
    let at_hit = over + shadows.rain_from.xyz * ((lands - p.z) / metrics.z);
    if step_eave > 1.2 && (number & 3u) == 0u {
        // Roof eave drip falling vertically from roof edge.
        let drip_t = fract(falls.air.z * 1.45 + rain_random(cell, 13u).x);
        let drop_y = 0.5 * 9.8 * drip_t * drip_t;
        if drop_y > step_eave { return nothing(); }
        let at = at_hit - vec3(0.0, drop_y, 0.0);
        let far = ahead(at);
        if far <= 0.15 { return nothing(); }
        let across = normalize(cross(vec3(0.0, -1.0, 0.0), at - eye) + vec3(1e-5, 0.0, 0.0));
        let half_w = max(0.005, 0.55 * pixel_at(far));
        var drop: Drop;
        drop.world = at + vec3(0.0, 0.09 * corner.y, 0.0) + across * (half_w * corner.x);
        drop.clip = view.view_proj * vec4(drop.world, 1.0);
        drop.local = corner;
        drop.shows = vec2(0.75 * smoothstep(0.4, 1.0, far), -1.0);
        drop.light = lamp_light(at);
        return drop;
    }
    let at = at_hit;
    let far = ahead(at);
    let off = distance(at, eye);
    let size = SPLASH_SIZE * (0.7 + 0.6 * place.z);
    let shows = 0.75 * smoothstep(0.5 * SPLASH_SIDE, 0.3 * SPLASH_SIDE, off) * smoothstep(0.4, 1.0, far);
    if far <= 0.1 || shows < 0.004 { return nothing(); }
    let m = view.unjittered_view_proj;
    let right = normalize(vec3(m[0].x, 0.0, m[2].x) + vec3(1e-5, 0.0, 0.0));
    var drop: Drop;
    drop.world = at + right * (0.5 * size * corner.x) + vec3(0.0, size * (0.5 * corner.y + 0.42), 0.0);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = vec2(corner.x, corner.y + 0.84);
    drop.shows = vec2(shows, life);
    drop.light = lamp_light(at + vec3(0.0, 0.05, 0.0));
    drop.seed = number + 977u * u32(clock);
    return drop;
}

// Falling snowflakes: 3 camera-wrapping boxes with turbulent sinusoidal flutter and wind drift.
fn snowflake(corner: vec2<f32>, number: u32) -> Drop {
    let idx = number - SNOW_FIRST;
    let kind = idx / SNOW_BOX;
    let side = falls.snow_boxes[kind].w;
    let eye = view.camera_xyz_time.xyz;
    let cell = vec2(i32(idx), i32(kind) + 21);
    let r0 = rain_random(cell, 3u);
    let high = r0.x * side + falls.snow_boxes[kind].y;
    let lap = falls.snow_laps[kind] + u32(floor(high / side) + 8.0);
    let place = rain_random(cell, 5u + lap);
    let gust_band = rain_noise((eye.xz + place.xy * side - falls.air.xy) / 14.0);
    if place.z > falls.snow_goes.w * (0.52 + 0.95 * gust_band) { return nothing(); }

    let flat_at = place.xy * side + falls.snow_boxes[kind].xz;
    let within = vec3(flat_at.x, high, flat_at.y);
    let away = within - side * floor(within / side) - 0.5 * side;
    // Per-flake aerodynamic flutter & swirling eddy motion.
    let phase = falls.air.z * (1.8 + 1.4 * r0.y) + r0.z * 6.28318;
    let sway_amp = 0.22 + 0.28 * r0.y;
    let swirl = vec3(sin(phase), 0.18 * sin(phase * 1.7 + 1.0), cos(phase * 0.85)) * sway_amp;
    let middle = eye + away + swirl;
    let far = ahead(middle);
    if far <= 0.12 || kept_off(middle) { return nothing(); }

    let off = length(away);
    var shows = array(0.92, 0.78, 0.52)[kind] * smoothstep(0.5 * side, 0.34 * side, off);
    if kind > 0u { shows *= smoothstep(0.30, 0.48, off / falls.snow_boxes[kind - 1u].w); }
    shows *= smoothstep(0.25, 0.85, far);

    let radius = array(0.011, 0.022, 0.055)[kind] * (0.65 + 0.75 * r0.z);
    let wind_speed = length(falls.wind_meta.xy);
    // In strong blizzard winds, fast snowflakes elongate slightly along motion blur direction.
    let stretch = 1.0 + clamp((wind_speed - 8.0) / 12.0, 0.0, 1.6);
    let half_w = max(radius, 0.72 * pixel_at(far));
    shows *= clamp(radius / half_w, 0.25, 1.0);
    if shows < 0.005 { return nothing(); }

    let vel_dir = normalize(falls.snow_goes.xyz + vec3(1e-5, -0.1, 0.0));
    let right = normalize(cross(vel_dir, middle - eye) + vec3(1e-5, 0.0, 0.0));
    let up = normalize(cross(middle - eye, right));
    var drop: Drop;
    drop.world = middle + right * (half_w * corner.x) + up * (half_w * stretch * corner.y);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -3.0);
    drop.light = lamp_light(middle);
    drop.seed = number;
    return drop;
}

// Ground-skimming wind-blown snow spindrift streaming across drifts and frozen lakes.
fn spindrift_plume(corner: vec2<f32>, number: u32) -> Drop {
    let idx = number - SPINDRIFT;
    let wind = falls.wind_meta.xy;
    let wind_speed = length(wind);
    if wind_speed < 4.5 || falls.medium.z < 0.20 { return nothing(); }
    let w_dir = wind / wind_speed;
    let w_perp = vec2(-w_dir.y, w_dir.x);
    let side = 34.0;
    let cell = vec2(i32(idx), 53);
    let r = rain_random(cell, 11u);
    let drift_drive = clamp((wind_speed - 4.5) / 13.0, 0.0, 1.0) * falls.medium.z;
    if r.z > drift_drive { return nothing(); }

    let eye = view.camera_xyz_time.xyz;
    let move_xz = falls.air.xy * 0.72;
    let pos_xz = fract(r.xy + (move_xz - eye.xz) / side) - 0.5;
    let over = vec3(eye.x + pos_xz.x * side, eye.y, eye.z + pos_xz.y * side);
    let hit = surface_under(over);
    if hit.w < 0.5 { return nothing(); }
    let lift = 0.08 + 0.55 * r.z * drift_drive + 0.14 * sin(falls.air.z * 3.5 + r.x * 12.0);
    let at = hit.xyz + vec3(0.0, lift, 0.0);
    let far = ahead(at);
    let off = distance(at, eye);
    if far <= 0.35 || kept_off(at + vec3(0.0, 0.25, 0.0)) { return nothing(); }
    let shows = 0.28 * drift_drive * smoothstep(0.5 * side, 0.22 * side, off) * smoothstep(0.4, 1.5, far);
    if shows < 0.005 { return nothing(); }

    let along_w = vec3(w_dir.x, 0.04, w_dir.y);
    let across_w = normalize(cross(along_w, at - eye) + vec3(0.0, 1.0, 0.0));
    let half_l = 0.55 + 1.15 * r.y;
    let half_h = 0.10 + 0.16 * r.x;
    var drop: Drop;
    drop.world = at + along_w * (half_l * corner.x) + across_w * (half_h * corner.y);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -3.0);
    drop.light = lamp_light(at);
    drop.seed = number + 17u;
    return drop;
}

// Saltating ground sand streamers and airborne swirling dust streaks.
fn sand_particle(corner: vec2<f32>, number: u32) -> Drop {
    let idx = number - SAND_FIRST;
    let dust = falls.medium.y;
    let wind = falls.wind_meta.xy;
    let wind_speed = length(wind);
    let w_dir = select(vec2(1.0, 0.0), wind / max(wind_speed, 1e-4), wind_speed > 0.1);
    let cell = vec2(i32(idx), 67);
    let r = rain_random(cell, 19u);
    if r.z > dust * (0.55 + 0.55 * rain_noise((view.camera_xyz_time.xz - falls.air.xy) * 0.06 + r.xy * 5.0)) {
        return nothing();
    }
    let eye = view.camera_xyz_time.xyz;
    let is_saltating = (idx & 1u) == 0u;
    let side = select(40.0, 26.0, is_saltating);
    let speed_mul = select(0.75, 0.52, is_saltating);
    let move_xz = falls.air.xy * speed_mul;
    let rel_xz = (fract(r.xy + (move_xz - eye.xz) / side) - 0.5) * side;

    var at: vec3<f32>;
    var half_l: f32;
    var half_h: f32;
    var shows: f32;
    if is_saltating {
        let over = vec3(eye.x + rel_xz.x, eye.y, eye.z + rel_xz.y);
        let hit = surface_under(over);
        if hit.w < 0.5 { return nothing(); }
        let bounce = abs(sin(falls.air.z * (4.2 + 3.0 * r.x) + r.y * 15.0));
        at = hit.xyz + vec3(0.0, 0.06 + 0.85 * r.z * bounce, 0.0);
        half_l = 0.45 + 0.85 * r.y;
        half_h = 0.08 + 0.14 * r.x;
        shows = 0.34 * dust;
    } else {
        let h_rel = (fract(r.z + (0.25 * sin(falls.air.z * 0.8 + r.x * 9.0) - eye.y / 14.0)) - 0.35) * 14.0;
        at = vec3(eye.x + rel_xz.x, eye.y + h_rel, eye.z + rel_xz.y);
        half_l = 0.75 + 1.35 * r.y;
        half_h = 0.18 + 0.32 * r.x;
        shows = 0.24 * dust;
    }
    let far = ahead(at);
    let off = distance(at, eye);
    if far <= 0.3 || kept_off(at + vec3(0.0, 0.3, 0.0)) { return nothing(); }
    shows *= smoothstep(0.5 * side, 0.24 * side, off) * smoothstep(0.35, 1.4, far);
    if shows < 0.005 { return nothing(); }

    let along_w = vec3(w_dir.x, 0.06 * sin(falls.air.z * 2.1 + r.x * 8.0), w_dir.y);
    let across_w = normalize(cross(along_w, at - eye) + vec3(0.0, 1.0, 0.0));
    var drop: Drop;
    drop.world = at + along_w * (half_l * corner.x) + across_w * (half_h * corner.y);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -4.0);
    drop.light = lamp_light(at);
    drop.seed = number;
    return drop;
}

// Wind-driven 3D tumbling & fluttering organic forest leaves.
fn wind_leaf(corner: vec2<f32>, number: u32) -> Drop {
    let idx = number - LEAVES_FIRST;
    let drive = falls.medium.w;
    let cell = vec2(i32(idx), 89);
    let r0 = rain_random(cell, 23u);
    if r0.z > drive { return nothing(); }
    let side = 28.0;
    let eye = view.camera_xyz_time.xyz;
    let t = falls.air.z;
    // Leaves ride gusts at ~0.68 of wind speed, lifting in eddies and fluttering down.
    let travel_xz = falls.air.xy * (0.58 + 0.22 * r0.x);
    let rel_xz = (fract(r0.xy + (travel_xz - eye.xz) / side) - 0.5) * side;
    let eddy = sin(t * (1.5 + 1.2 * r0.y) + r0.x * 19.0);
    let hit = surface_under(vec3(eye.x + rel_xz.x, eye.y, eye.z + rel_xz.y));
    let base_y = select(eye.y - 1.2, hit.y, hit.w > 0.5);
    let lift = 0.25 + (1.2 + 3.4 * drive * r0.z) * (0.5 + 0.5 * eddy);
    let at = vec3(eye.x + rel_xz.x, base_y + lift, eye.z + rel_xz.y);
    let far = ahead(at);
    let off = distance(at, eye);
    if far <= 0.3 || kept_off(at) { return nothing(); }
    let shows = smoothstep(0.5 * side, 0.28 * side, off) * smoothstep(0.35, 1.0, far);
    if shows < 0.01 { return nothing(); }

    // 3D tumbling orientation (spin + pitch + roll).
    let spin = t * (4.5 + 4.0 * r0.x) + r0.y * 6.28;
    let pitch = t * (3.1 + 2.5 * r0.z) + r0.x * 6.28;
    let cs = cos(spin);
    let sn = sin(spin);
    let cp = cos(pitch);
    let sp = sin(pitch);
    let axis_u = vec3(cs, sp * 0.6, sn);
    let axis_v = vec3(-sn * cp, cp, cs * cp);
    let size = max(0.055 + 0.05 * r0.y, 1.3 * pixel_at(far));
    var drop: Drop;
    drop.world = at + axis_u * (size * corner.x) + axis_v * (size * 0.65 * corner.y);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -5.0);
    drop.light = lamp_light(at);
    drop.seed = number;
    return drop;
}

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
