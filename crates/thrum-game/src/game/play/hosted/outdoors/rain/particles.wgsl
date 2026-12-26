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

