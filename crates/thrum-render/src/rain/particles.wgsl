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
@group(3) @binding(1) var shaft_blur: texture_2d<f32>;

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
    // >= 0: splash age; -0.5: eave drip teardrop; -1: rain streak; -2: fullscreen veil;
    // -3: snow; -3.25: spindrift; -4: sand/dust; -5: leaf; -6: HDR lightning bolt.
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

// Conservative clip-space frustum cull so off-screen particles skip vertex probe & lamp lighting.
fn off_screen(at: vec3<f32>, radius: f32) -> bool {
    let c = view.view_proj * vec4(at, 1.0);
    if c.w <= 0.0 { return true; }
    let m = view.unjittered_view_proj;
    let sx = length(vec3(m[0].x, m[1].x, m[2].x));
    let sy = length(vec3(m[0].y, m[1].y, m[2].y));
    let sw = length(vec3(m[0].w, m[1].w, m[2].w));
    return abs(c.x) > c.w * 1.05 + (sx + sw) * radius
        || abs(c.y) > c.w * 1.05 + (sy + sw) * radius;
}

fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.02);
    return (1.0 - g2) / (4.0 * HALF_TURN * pow(denom, 1.5));
}

// Open-sky ambient day-vs-night key (`0.0` at deep night, `1.0` at twilight/day).
// Sampling `late_ambient` well above all probe cascades returns the unoccluded horizontal sky
// irradiance in physical RGB lux even when the camera is indoors, with zero probe atlas fetches.
fn sky_day_share() -> f32 {
    let sky_up = late_ambient(
        view.camera_xyz_time.xyz + vec3(0.0, 10000.0, 0.0),
        vec3(0.0, 1.0, 0.0),
        1.0,
    );
    let sky_lux = dot(sky_up, vec3(0.2126, 0.7152, 0.0722));
    return smoothstep(2.0, 600.0, sky_lux);
}

// Warm Mie forward-scattering golden rim highlight for rain streaks, drips, and splashes caught in
// direct sunlight breaking through storm clouds (fragment-stage safe: reads `late_cloud` and
// `late_point_seen`).
fn sunshower_rain_rim(at: vec3<f32>) -> vec3<f32> {
    let rain_w = falls.goes.w;
    if rain_w <= 0.002 || rain_w >= 0.85 || light.direction_to_light.y <= 0.04 {
        return vec3(0.0);
    }
    let cloud_sun = late_cloud(at);
    if cloud_sun <= 0.15 {
        return vec3(0.0);
    }
    let sun_open = smoothstep(0.15, 0.45, cloud_sun)
        * smoothstep(0.04, 0.10, light.direction_to_light.y)
        * (1.0 - smoothstep(0.55, 0.85, rain_w));
    let from_eye = normalize(at - view.camera_xyz_time.xyz);
    let cos_sun = dot(from_eye, light.direction_to_light.xyz);
    let rain_atten = 1.0 - 0.65 * smoothstep(0.35, 0.95, rain_w);
    let direct_lift = max(rain_atten - (1.0 - 0.85 * rain_w), 0.0)
        * (0.06 + 0.5 * pow(max(cos_sun, 0.0), 6.0));
    let mie = min(4.0 * HALF_TURN * hg_phase(cos_sun, 0.65), 4.5);
    let rim = (0.08 + 0.36 * mie) * rain_atten;
    let seen = late_point_seen(at);
    return light.irradiance.rgb * (seen * cloud_sun * sun_open)
        * (vec3(direct_lift) + vec3(1.16, 0.95, 0.70) * rim) / HALF_TURN;
}

fn sky_light(at: vec3<f32>) -> vec3<f32> {
    let from_eye = normalize(at - view.camera_xyz_time.xyz);
    let sky = 0.62 * late_ambient(at, vec3(0.0, 1.0, 0.0), 1.0)
        + 0.38 * late_ambient(at, vec3(0.0, -1.0, 0.0), 1.0);
    let cos_sun = dot(from_eye, light.direction_to_light.xyz);
    let sun_fwd = max(cos_sun, 0.0);
    let sun_up = max(light.direction_to_light.y, 0.0);
    let rain_phase = 0.06 + 0.5 * pow(sun_fwd, 6.0);
    let dust_drive = clamp(falls.medium.y, 0.0, 1.0);
    let snow_drive = clamp(
        max(smoothstep(0.0, 0.25, falls.snow_goes.w), smoothstep(0.30, 0.55, falls.medium.z)),
        0.0,
        1.0,
    ) * (1.0 - dust_drive) * (1.0 - clamp(falls.goes.w, 0.0, 1.0));
    // Opaque/diffusely scattering airborne particles (dust, snow, spindrift, dry wind leaves)
    // scatter direct sunlight broadly instead of narrow specular glare.
    let leaf_dry = smoothstep(0.02, 0.20, falls.medium.w) * (1.0 - falls.goes.w);
    let diffuse_drive = clamp(
        max(dust_drive, max(snow_drive, leaf_dry)),
        0.0,
        1.0,
    );
    let scatter_phase = 0.24 + 0.38 * sun_up + 0.25 * (4.0 * HALF_TURN * hg_phase(cos_sun, 0.35));
    // Keep snow/spindrift solar scatter crisp and controlled so winter flakes pop cool-white, never yellow glow.
    let toned_scatter = scatter_phase * mix(1.0, 0.52, snow_drive);
    let sun_phase = mix(rain_phase, max(rain_phase, toned_scatter), diffuse_drive);
    let overcast_atten = (1.0 - 0.85 * falls.goes.w) * (1.0 - 0.42 * falls.snow_goes.w);
    // Vertex-visible camera-height solar irradiance (matches sun_irradiance within the near particle boxes).
    let sun_raw = light.irradiance.rgb;
    let sun_lum = dot(sun_raw, vec3(0.2126, 0.7152, 0.0722));
    // Neutralize low-angle warm solar scatter on snow while keeping dust warm sunlit ochre.
    let sun_colored = mix(sun_raw, vec3(sun_lum), 0.90 * snow_drive);
    let raw_through = sun_colored * sun_phase * overcast_atten;
    // Lift ambient sky bounce and soft-compress direct solar lift on snow so flakes & spindrift
    // read as crisp, luminous cool winter-white (~1.55..1.85x ambient sky), never mid-grey or glowing yellow.
    let sky_lum_raw = max(dot(sky, vec3(0.2126, 0.7152, 0.0722)), 0.0);
    let sky_lum = max(sky_lum_raw, 1.0);
    let sky_base = mix(sky, vec3(sky_lum_raw), 0.45 * snow_drive) * mix(1.0, 1.38, snow_drive);
    let through_lum = dot(raw_through, vec3(0.2126, 0.7152, 0.0722));
    let snow_cap = sky_lum * 0.64;
    let compressed_lum = snow_cap * through_lum / (snow_cap + through_lum);
    let snow_scale = select(1.0, compressed_lum / max(through_lum, 1e-4), through_lum > 1e-4);
    let through = raw_through * mix(1.0, snow_scale, snow_drive);
    // Warm sunlit ochre lift during dust storms; crisp cool winter-white tint for snow/spindrift.
    let dust_warm = mix(vec3(1.0), vec3(1.02, 1.12, 1.22), dust_drive);
    let snow_cool = mix(vec3(1.0), vec3(0.90, 0.94, 1.0), snow_drive);
    // Lightning flashes illuminate falling raindrops, snowflakes, and curtains immediately,
    // scaled by the open-sky key so nocturnal rain sparkles electric cyan-blue instead of white.
    var flash = vec3(0.0);
    if falls.bolt.w > 0.001 {
        flash = vec3(0.75, 0.88, 1.08) * (falls.bolt.w * 2200.0 * mix(0.00048, 1.0, sky_day_share()));
    }
    return ((sky_base + through) * dust_warm * snow_cool + flash) / HALF_TURN;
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
    let metrics = environment_light.weather.rain_metrics;
    if metrics.x <= 0.0 || distance(at, shadows.eye.xyz) >= metrics.x { return false; }
    let p = (environment_light.weather.rain_view_proj * vec4(at, 1.0)).xyz;
    let texel = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE);
    return rain_depth(vec2<i32>(floor(texel))) > p.z;
}

// Project an (x, z) place onto the highest exposed surface in the precipitation height map.
fn surface_under(over: vec3<f32>) -> vec4<f32> {
    let metrics = environment_light.weather.rain_metrics;
    if metrics.x <= 0.0 { return vec4(over, 0.0); }
    let p = (environment_light.weather.rain_view_proj * vec4(over, 1.0)).xyz;
    let texel = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE);
    let lands = rain_depth(vec2<i32>(floor(texel)));
    if lands <= 0.0 || lands >= 1.0 { return vec4(over, 0.0); }
    let at = over + environment_light.weather.rain_from.xyz * ((lands - p.z) / metrics.z);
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
    let least = 0.72 * pixel_at(far);
    let half_wide = max(0.5 * wide, least);
    shows *= 0.5 * wide / half_wide;
    if shows < 0.004 || off_screen(middle, 0.5 * long + half_wide) { return nothing(); }
    let across = normalize(cross(way, middle - eye));
    var drop: Drop;
    drop.world = middle + way * (0.5 * long * corner.y) + across * (half_wide * corner.x);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -1.0);
    drop.light = lamp_light(middle) + sky_light(middle);
    return drop;
}

fn splash(corner: vec2<f32>, number: u32) -> Drop {
    let cell = vec2(i32(number), 9);
    let eye = view.camera_xyz_time.xyz;
    let metrics = environment_light.weather.rain_metrics;
    // Half of splash instances anchor world-locked drip streams along roof overhang eaves so droplets
    // fall continuously from the outer roof lip rather than teleporting every splash cycle.
    if (number & 1u) == 0u && metrics.x > 0.0 {
        let eave_place = rain_random(cell, 7u);
        if eave_place.z <= 0.15 + 0.85 * falls.goes.w {
            let eave_flat = eave_place.xy - eye.xz / SPLASH_SIDE;
            let eave_away = (eave_flat - floor(eave_flat) - 0.5) * SPLASH_SIDE;
            let eave_over = vec3(eye.x + eave_away.x, eye.y, eye.z + eave_away.y);
            let ep = (environment_light.weather.rain_view_proj * vec4(eave_over, 1.0)).xyz;
            let e_texel = (ep.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE);
            let eti = vec2<i32>(floor(e_texel));
            let e_lands = rain_depth(eti);
            if e_lands > 0.0 && e_lands < 1.0 {
                let n_px = rain_depth(eti + vec2(3, 0));
                let n_nx = rain_depth(eti - vec2(3, 0));
                let n_py = rain_depth(eti + vec2(0, 3));
                let n_ny = rain_depth(eti - vec2(0, 3));
                let d_px = select(0.0, e_lands - n_px, n_px > 0.0);
                let d_nx = select(0.0, e_lands - n_nx, n_nx > 0.0);
                let d_py = select(0.0, e_lands - n_py, n_py > 0.0);
                let d_ny = select(0.0, e_lands - n_ny, n_ny > 0.0);
                var raw_step = 0.0;
                var out_step = vec2<i32>(0, 0);
                if d_px > raw_step { raw_step = d_px; out_step = vec2(1, 0); }
                if d_nx > raw_step { raw_step = d_nx; out_step = vec2(-1, 0); }
                if d_py > raw_step { raw_step = d_py; out_step = vec2(0, 1); }
                if d_ny > raw_step { raw_step = d_ny; out_step = vec2(0, -1); }
                let inv_z = 1.0 / max(metrics.z, 1e-4);
                let step_eave = raw_step * inv_z;
                if step_eave > 1.45 {
                    let n1 = rain_depth(eti + out_step);
                    let n2 = rain_depth(eti + out_step * 2);
                    let d1 = select(0.0, (e_lands - n1) * inv_z, n1 > 0.0);
                    let d2 = select(0.0, (e_lands - n2) * inv_z, n2 > 0.0);
                    let edge_texels = select(select(3.4, 2.4, d2 > 1.45), 1.4, d1 > 1.45);
                    let rm = environment_light.weather.rain_view_proj;
                    let rx = vec3(rm[0].x, 0.0, rm[2].x);
                    let ry = vec3(-rm[0].y, 0.0, -rm[2].y);
                    let out_raw = rx * f32(out_step.x) + ry * f32(out_step.y);
                    let out_dir = out_raw / max(length(out_raw), 1e-4);
                    let at_hit = eave_over + environment_light.weather.rain_from.xyz * ((e_lands - ep.z) * inv_z);
                    let eave_lip = at_hit + out_dir * (edge_texels * max(metrics.y, 0.06));
                    let fall_span = max(step_eave - 0.08, 0.12);
                    let fall_time = clamp(sqrt(2.0 * fall_span / 9.8), 0.30, 1.15);
                    let drip_t = fract(falls.air.z / fall_time + rain_random(cell, 13u).x);
                    let drop_y = 0.08 + fall_span * drip_t * drip_t;
                    let at = eave_lip - vec3(0.0, drop_y, 0.0);
                    let far = ahead(at);
                    let eave_edge = smoothstep(0.5 * SPLASH_SIDE, 0.34 * SPLASH_SIDE, length(eave_away));
                    if far > 0.15 && eave_edge > 0.01 {
                        let base_w = 0.0024;
                        let half_w = max(base_w, 0.55 * pixel_at(far));
                        let aa_atten = base_w / half_w;
                        let shows = 0.52 * aa_atten * smoothstep(0.35, 0.95, far) * eave_edge;
                        if shows < 0.004 || off_screen(at, 0.072 + half_w) { return nothing(); }
                        let across = normalize(cross(vec3(0.0, -1.0, 0.0), at - eye) + vec3(1e-5, 0.0, 0.0));
                        var drop: Drop;
                        drop.world = at + vec3(0.0, 0.072 * corner.y, 0.0) + across * (half_w * corner.x);
                        drop.clip = view.view_proj * vec4(drop.world, 1.0);
                        drop.local = corner;
                        drop.shows = vec2(shows, -0.5);
                        let raw_lamp = lamp_light(at);
                        let lamp_peak = max(raw_lamp.r, max(raw_lamp.g, raw_lamp.b));
                        drop.light = raw_lamp / (1.0 + lamp_peak * 0.65) + sky_light(at);
                        return drop;
                    }
                }
            }
        }
    }
    let clock = falls.air.z / SPLASH_LIFE + rain_random(cell, 1u).x;
    let life = fract(clock);
    let place = rain_random(cell, 2u + u32(clock));
    if place.z > 0.1 + 0.9 * falls.goes.w { return nothing(); }
    let flat_at = place.xy - eye.xz / SPLASH_SIDE;
    let away = (flat_at - floor(flat_at) - 0.5) * SPLASH_SIDE;
    let over = vec3(eye.x + away.x, eye.y, eye.z + away.y);
    let p = (environment_light.weather.rain_view_proj * vec4(over, 1.0)).xyz;
    let texel = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE);
    let ti = vec2<i32>(floor(texel));
    let lands = rain_depth(ti);
    if metrics.x <= 0.0 || lands <= 0.0 || lands >= 1.0 { return nothing(); }
    let at = over + environment_light.weather.rain_from.xyz * ((lands - p.z) / metrics.z);
    let far = ahead(at);
    let off = distance(at, eye);
    let size = SPLASH_SIZE * (0.7 + 0.6 * place.z);
    let shows = 0.75 * smoothstep(0.5 * SPLASH_SIDE, 0.3 * SPLASH_SIDE, off) * smoothstep(0.4, 1.0, far);
    if far <= 0.1 || shows < 0.004 || off_screen(at, size) { return nothing(); }
    let m = view.unjittered_view_proj;
    let right = normalize(vec3(m[0].x, 0.0, m[2].x) + vec3(1e-5, 0.0, 0.0));
    var drop: Drop;
    drop.world = at + right * (0.5 * size * corner.x) + vec3(0.0, size * (0.5 * corner.y + 0.42), 0.0);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = vec2(corner.x, corner.y + 0.84);
    drop.shows = vec2(shows, life);
    let lit_at = at + vec3(0.0, 0.05, 0.0);
    drop.light = lamp_light(lit_at) + sky_light(lit_at);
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
    if place.z > falls.snow_goes.w * (0.62 + 0.88 * gust_band) { return nothing(); }

    let flat_at = place.xy * side + falls.snow_boxes[kind].xz;
    let within = vec3(flat_at.x, high, flat_at.y);
    let away = within - side * floor(within / side) - 0.5 * side;
    // Per-flake aerodynamic flutter & swirling eddy motion.
    let phase = falls.air.z * (1.9 + 1.5 * r0.y) + r0.z * 6.28318;
    let sway_amp = 0.24 + 0.30 * r0.y;
    let swirl = vec3(sin(phase), 0.18 * sin(phase * 1.7 + 1.0), cos(phase * 0.85)) * sway_amp;
    let middle = eye + away + swirl;
    let far = ahead(middle);
    // Hard near-plane cull prevents oversized blobs directly in front of the lens.
    if far <= 1.05 || kept_off(middle) { return nothing(); }

    let off = length(away);
    let detail_u = falls.snow_laps.w;
    let tier_frac = clamp(f32(detail_u) / 3.0, 0.0, 1.0);
    let tier_boost = mix(1.18, 1.0, tier_frac);
    let tier_size = select(mix(1.08, 1.0, tier_frac), 1.18, detail_u == 0u);
    var shows = min(array(0.95, 0.88, 0.70)[kind] * tier_boost, 0.98)
        * smoothstep(0.5 * side, 0.32 * side, off);
    if kind > 0u { shows *= smoothstep(0.28, 0.46, off / falls.snow_boxes[kind - 1u].w); }
    shows *= smoothstep(1.05, 2.2, far);

    // Natural crisp flake radii: near (0.011..0.021), mid (0.020..0.036), far (0.036..0.062).
    let min_r = array(0.011, 0.020, 0.036)[kind];
    let max_r = array(0.021, 0.036, 0.062)[kind];
    let draw_r = mix(min_r, max_r, r0.z) * tier_size;

    let min_px = pixel_at(far);
    let half_w = max(draw_r, 0.90 * min_px);
    shows *= clamp(draw_r / half_w, 0.38, 1.0);
    if shows < 0.005 { return nothing(); }

    let wind_speed = length(falls.wind_meta.xy);
    let to_flake = normalize(middle - eye);
    let eddy_tilt = 0.08 * wind_speed * sin(phase * 1.15 + r0.z * 6.28318);
    let vel_dir = normalize(falls.snow_goes.xyz + vec3(1e-5, -0.1 + eddy_tilt, 0.0));
    let proj_vel = vel_dir - to_flake * dot(vel_dir, to_flake);
    let proj_len = length(proj_vel);
    let along = select(vec3(0.0, 1.0, 0.0), proj_vel / max(proj_len, 1e-4), proj_len > 0.02);
    let right = normalize(cross(to_flake, along) + vec3(1e-5, 0.0, 0.0));
    let up = normalize(cross(right, to_flake));
    // In strong blizzard winds (> 10 m/s), flakes vary organically from compact tumbling flakes to
    // slender crisp wind-driven streaks rather than uniform pills.
    let blizzard_wind = smoothstep(10.0, 18.0, wind_speed);
    let wind_gate = smoothstep(6.5, 11.0, wind_speed);
    let raw_stretch = 1.0 + (clamp((wind_speed - 6.5) / 14.0, 0.0, 0.25) + 1.25 * blizzard_wind) * proj_len;
    let stretch = mix(1.0, max(1.0, raw_stretch * mix(0.65, 1.15, r0.y)), wind_gate);
    let stretch_amount = clamp((stretch - 1.0) / 1.5, 0.0, 1.0);
    let half_across = max(half_w * mix(1.0, 0.72, stretch_amount), 0.75 * min_px);
    if off_screen(middle, half_w * stretch) { return nothing(); }
    var drop: Drop;
    drop.world = middle + right * (half_across * corner.x) + up * (half_w * stretch * corner.y);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -3.0);
    drop.light = lamp_light(middle) + sky_light(middle) * 1.12;
    drop.seed = number;
    return drop;
}

// Ground-skimming wind-blown snow spindrift streaming across exposed snowy drifts in gale winds.
fn spindrift_plume(corner: vec2<f32>, number: u32) -> Drop {
    let idx = number - SPINDRIFT;
    let wind = falls.wind_meta.xy;
    let wind_speed = length(wind);
    let snow_supply = max(falls.medium.z, falls.snow_goes.w * 0.85);
    // Gate spindrift strictly to true gale-force wind (>= 11.5 m/s) so calm/moderate snowfall
    // never spawns floating ground discs.
    if wind_speed < 11.5 || snow_supply < 0.35 { return nothing(); }
    let w_dir = wind / wind_speed;
    let side = 36.0;
    let cell = vec2(i32(idx), 53);
    let r = rain_random(cell, 11u);
    let r2 = rain_random(cell, 29u);
    let r3 = rain_random(cell, 43u);
    let drift_drive = smoothstep(11.5, 16.5, wind_speed)
        * smoothstep(0.35, 0.85, snow_supply);
    if drift_drive <= 0.005 || r.z > 0.24 + 0.76 * drift_drive { return nothing(); }

    let eye = view.camera_xyz_time.xyz;
    let move_xz = falls.air.xy * (0.64 + 0.26 * r2.x);
    let pos_xz = fract(r.xy + (move_xz - eye.xz) / side) - 0.5;
    let over = vec3(eye.x + pos_xz.x * side, eye.y, eye.z + pos_xz.y * side);
    let hit = surface_under(over);
    // Strict open-water exclusion: open river/lake surfaces sit below y = 0.28 m while snowy banks,
    // meadow, and terrace sit above y = 0.28 m.
    if hit.w < 0.5 || hit.y <= 0.28 { return nothing(); }

    // Organic per-particle turbulence: +/-18 deg azimuth spread, varied scale (0.50x..1.35x),
    // and terrain-hugging height (0.08..0.62 m) so plumes read as billowing wind-torn wisps.
    let yaw_jitter = (r3.x - 0.5) * 0.6283185;
    let cy = cos(yaw_jitter);
    let sy = sin(yaw_jitter);
    let p_dir = vec2(w_dir.x * cy - w_dir.y * sy, w_dir.x * sy + w_dir.y * cy);
    let along_xz = vec3(p_dir.x, 0.0, p_dir.y);
    let scale = mix(0.52, 1.38, r3.z);
    let half_l = mix(1.05, 1.80, r2.y * (0.55 + 0.45 * drift_drive)) * scale;
    let half_h = mix(0.15, 0.28, r2.x) * scale;

    // Reject if either horizontal tip lands over open water or straddles a roof eave / wall cliff.
    let tip_span = max(half_l, 1.25);
    let hit_back = surface_under(over - along_xz * tip_span);
    let hit_fwd = surface_under(over + along_xz * tip_span);
    if hit_back.w < 0.5 || hit_back.y <= 0.28 || hit_fwd.w < 0.5 || hit_fwd.y <= 0.28 {
        return nothing();
    }
    if abs(hit_fwd.y - hit.y) > 0.9 || abs(hit_back.y - hit.y) > 0.9 {
        return nothing();
    }

    let wave = 0.5 + 0.5 * sin(falls.air.z * (2.6 + 1.8 * r2.y) + r2.z * 18.0);
    let height_t = pow(r2.z, 1.35) * (0.45 + 0.55 * drift_drive) * (0.65 + 0.35 * wave);
    let lift = mix(0.08, 0.62, height_t);
    let at = vec3(hit.x, hit.y + lift, hit.z);
    let far = ahead(at);
    let off = distance(at, eye);
    let tip_off = along_xz * (half_l + 0.30);
    let perp_off = vec3(-p_dir.y, 0.0, p_dir.x) * 0.9;
    // Strict shelter & doorway exclusion at center and both tips, clamped above local slope so
    // open uphill snowbanks never self-shadow while shed eaves and openings stay 100% clear.
    if far <= 3.2
        || off_screen(at, half_l + half_h)
        || kept_off(at)
        || kept_off(at + vec3(0.0, 0.15, 0.0))
        || kept_off(at + vec3(0.0, 0.45, 0.0))
        || kept_off(vec3(at.x - tip_off.x, max(at.y, hit_back.y + 0.25), at.z - tip_off.z))
        || kept_off(vec3(at.x + tip_off.x, max(at.y, hit_fwd.y + 0.25), at.z + tip_off.z))
        || kept_off(at + perp_off + vec3(0.0, 0.40, 0.0))
        || kept_off(at - perp_off + vec3(0.0, 0.40, 0.0))
    {
        return nothing();
    }

    let detail = f32(falls.snow_laps.w);
    let tier_boost = mix(1.12, 1.0, clamp(detail / 3.0, 0.0, 1.0));
    let gust = 0.72 + 0.48 * rain_noise((at.xz - falls.air.xy * 0.82) / 10.0);
    let shore_fade = smoothstep(0.28, 0.48, min(hit.y, min(hit_back.y, hit_fwd.y)));
    let peak = mix(0.26, 0.38, drift_drive) * tier_boost;
    let pitch = 0.04 + 0.08 * (r3.y - 0.35) + 0.06 * sin(falls.air.z * 2.2 + r2.x * 11.0);
    let along_w = normalize(vec3(p_dir.x, pitch, p_dir.y));
    let to_eye = normalize(eye - at);
    let raw_across = cross(along_w, to_eye);
    let across_len = length(raw_across);
    let shows = clamp(peak * gust, 0.0, 0.38)
        * shore_fade
        * smoothstep(0.5 * side, 0.22 * side, off)
        * smoothstep(3.2, 10.5, far)
        * smoothstep(0.16, 0.42, across_len);
    if shows < 0.005 { return nothing(); }

    let across_w = select(vec3(0.0, 1.0, 0.0), raw_across / max(across_len, 1e-4), across_len > 0.05);
    var drop: Drop;
    drop.world = at + along_w * (half_l * corner.x) + across_w * (half_h * corner.y);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -3.25);
    drop.light = lamp_light(at) + sky_light(at) * 1.12;
    drop.seed = number + 17u;
    return drop;
}

// Saltating ground sand wisps and low wind-sheared drifting dust plumes.
fn sand_particle(corner: vec2<f32>, number: u32) -> Drop {
    let idx = number - SAND_FIRST;
    let dust = falls.medium.y;
    let wind = falls.wind_meta.xy;
    let wind_speed = length(wind);
    let w_dir = select(vec2(1.0, 0.0), wind / max(wind_speed, 1e-4), wind_speed > 0.1);
    let cell = vec2(i32(idx), 67);
    let r = rain_random(cell, 19u);
    let r2 = rain_random(cell, 37u);
    let r3 = rain_random(cell, 59u);
    let gust_patch = rain_noise((view.camera_xyz_time.xz - falls.air.xy * 0.6) * 0.055 + r.xy * 4.5);
    if r.z > dust * (0.50 + 0.65 * gust_patch) {
        return nothing();
    }
    let eye = view.camera_xyz_time.xyz;
    let is_saltating = (idx & 1u) == 0u;
    let side = select(38.0, 28.0, is_saltating);
    let speed_mul = select(0.70, 0.48, is_saltating) * (0.85 + 0.30 * r2.x);
    let move_xz = falls.air.xy * speed_mul;
    let rel_xz = (fract(r.xy + (move_xz - eye.xz) / side) - 0.5) * side;
    let over = vec3(eye.x + rel_xz.x, eye.y, eye.z + rel_xz.y);
    let hit = surface_under(over);
    // Keep both saltating sand and low drifting dust wisps strictly clear of open water and riverbanks.
    if hit.w < 0.5 || hit.y <= 0.28 { return nothing(); }

    // Organic per-particle turbulence: +/-18 deg azimuth spread and varied scale (0.50x..1.35x).
    let yaw_jitter = (r3.x - 0.5) * 0.6283185;
    let cy = cos(yaw_jitter);
    let sy = sin(yaw_jitter);
    let p_dir = vec2(w_dir.x * cy - w_dir.y * sy, w_dir.x * sy + w_dir.y * cy);
    let along_xz = vec3(p_dir.x, 0.0, p_dir.y);
    let scale = mix(0.50, 1.35, r3.z);

    var at: vec3<f32>;
    var half_l: f32;
    var half_h: f32;
    var base_shows: f32;
    if is_saltating {
        let bounce = abs(sin(falls.air.z * (3.6 + 2.8 * r2.x) + r2.y * 15.0));
        at = hit.xyz + vec3(0.0, 0.06 + 0.38 * r2.z * bounce, 0.0);
        half_l = mix(0.88, 1.48, r2.y) * scale;
        half_h = half_l / mix(4.8, 6.4, r2.x);
        base_shows = mix(0.24, 0.34, r2.z) * dust;
    } else {
        let wave = 0.5 + 0.5 * sin(falls.air.z * (1.2 + 0.8 * r2.x) + r2.y * 11.0);
        let drift_h = 0.14 + 0.32 * r2.z + 0.12 * wave;
        at = hit.xyz + vec3(0.0, drift_h, 0.0);
        half_l = mix(1.05, 1.68, r2.y) * scale;
        half_h = half_l / mix(4.6, 6.0, r2.x);
        base_shows = mix(0.26, 0.36, r2.z) * dust;
    }
    if at.y <= 0.28 { return nothing(); }
    let tip_span = max(half_l, 1.25);
    let hit_back = surface_under(over - along_xz * tip_span);
    let hit_fwd = surface_under(over + along_xz * tip_span);
    if hit_back.w < 0.5 || hit_back.y <= 0.28 || hit_fwd.w < 0.5 || hit_fwd.y <= 0.28 {
        return nothing();
    }
    // Reject roof eaves, wall drop-offs, and abrupt ledges so wisps never hang across doorways.
    if abs(hit_fwd.y - hit.y) > 0.9 || abs(hit_back.y - hit.y) > 0.9 {
        return nothing();
    }
    let far = ahead(at);
    let off = distance(at, eye);
    let tip_off = along_xz * (half_l + 0.35);
    let w_perp = vec3(-p_dir.y, 0.0, p_dir.x) * 1.1;
    let probe = vec3(at.x, max(at.y, hit.y + 0.45), at.z);
    // Strictly keep sand/dust wisps out of sheltered interiors, overhanging eaves, and open shed doorways.
    if far <= 3.2
        || off_screen(at, half_l + half_h)
        || kept_off(at)
        || kept_off(at + vec3(0.0, 0.15, 0.0))
        || kept_off(at + vec3(0.0, 0.50, 0.0))
        || kept_off(vec3(at.x - tip_off.x, max(at.y, hit_back.y + 0.25), at.z - tip_off.z))
        || kept_off(vec3(at.x + tip_off.x, max(at.y, hit_fwd.y + 0.25), at.z + tip_off.z))
        || kept_off(probe + vec3(0.0, 0.0, 1.2))
        || kept_off(probe - vec3(0.0, 0.0, 1.2))
        || kept_off(probe + w_perp)
        || kept_off(probe - w_perp)
    {
        return nothing();
    }

    let shore_fade = smoothstep(0.28, 0.44, min(hit.y, min(hit_back.y, hit_fwd.y)));
    let pitch = 0.03 + 0.09 * (r3.y - 0.35) + 0.05 * sin(falls.air.z * 1.9 + r2.x * 10.0);
    let along_w = normalize(vec3(p_dir.x, pitch, p_dir.y));
    let to_eye = normalize(eye - at);
    let raw_across = cross(along_w, to_eye);
    let across_len = length(raw_across);
    // Fade wisps viewed nearly head-on along the wind axis and gently fade near foreground props.
    let shows = base_shows
        * shore_fade
        * smoothstep(0.5 * side, 0.22 * side, off)
        * smoothstep(3.2, 9.5, far)
        * smoothstep(0.18, 0.45, across_len);
    if shows < 0.004 { return nothing(); }
    let across_w = select(vec3(0.0, 1.0, 0.0), raw_across / max(across_len, 1e-4), across_len > 0.05);
    var drop: Drop;
    drop.world = at + along_w * (half_l * corner.x) + across_w * (half_h * corner.y);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -4.0);
    drop.light = lamp_light(at) + sky_light(at);
    drop.seed = number;
    return drop;
}

// Wind-driven 3D tumbling & fluttering organic forest leaves.
fn wind_leaf(corner: vec2<f32>, number: u32) -> Drop {
    let idx = number - LEAVES_FIRST;
    let drive = falls.medium.w;
    let cell = vec2(i32(idx), 89);
    let r0 = rain_random(cell, 23u);
    let r1 = rain_random(cell, 41u);
    if r0.z > drive { return nothing(); }
    let side = 28.0;
    let eye = view.camera_xyz_time.xyz;
    let t = falls.air.z;
    // Leaves ride gusts at ~0.68 of wind speed, lifting in eddies and fluttering down.
    let travel_xz = falls.air.xy * (0.56 + 0.24 * r1.x);
    let rel_xz = (fract(r0.xy + (travel_xz - eye.xz) / side) - 0.5) * side;
    let eddy = sin(t * (1.4 + 1.3 * r1.y) + r1.z * 19.0);
    let hit = surface_under(vec3(eye.x + rel_xz.x, eye.y, eye.z + rel_xz.y));
    let base_y = select(eye.y - 1.2, max(hit.y, 0.0), hit.w > 0.5);
    let lift = 0.28 + (1.1 + 3.2 * drive * r1.z) * (0.5 + 0.5 * eddy);
    let at = vec3(eye.x + rel_xz.x, base_y + lift, eye.z + rel_xz.y);
    let far = ahead(at);
    let off = distance(at, eye);
    let w_step = vec3(falls.wind_meta.x, 0.0, falls.wind_meta.y);
    let w_len = length(w_step);
    let w_off = select(vec3(0.0), w_step / max(w_len, 1e-4) * 0.6, w_len > 0.1);
    if far <= 1.0
        || kept_off(at)
        || kept_off(at + vec3(0.0, 0.35, 0.0))
        || kept_off(at - w_off)
    {
        return nothing();
    }
    let shows = smoothstep(0.5 * side, 0.28 * side, off) * smoothstep(1.0, 2.2, far);
    if shows < 0.01 { return nothing(); }

    // Orthonormal 3D tumbling orientation (yaw, fluttering pitch, continuous roll) without shear.
    let yaw = t * (3.6 + 3.2 * r1.x) + r1.y * 6.28318;
    let pitch = 0.68 * sin(t * (2.7 + 2.3 * r1.y) + r1.z * 6.28318);
    let roll = t * (4.2 + 3.4 * r1.z) + r1.x * 6.28318;
    let cy = cos(yaw);
    let sy = sin(yaw);
    let cp = cos(pitch);
    let sp = sin(pitch);
    let cr = cos(roll);
    let sr = sin(roll);
    let f0 = vec3(cy * cp, sp, sy * cp);
    let r_vec = vec3(-sy, 0.0, cy);
    let u0 = cross(r_vec, f0);
    let axis_u = f0 * cr + u0 * sr;
    let axis_v = -f0 * sr + u0 * cr;

    // Realistic full leaf length 0.045..0.095 m (half-length 0.0225..0.0475 m).
    let half_len = max(mix(0.0225, 0.0475, r1.y), 1.05 * pixel_at(far));
    let half_wid = half_len * (0.54 + 0.14 * r1.z);
    if off_screen(at, half_len + half_wid) { return nothing(); }
    var drop: Drop;
    drop.world = at + axis_u * (half_len * corner.x) + axis_v * (half_wid * corner.y);
    drop.clip = view.view_proj * vec4(drop.world, 1.0);
    drop.local = corner;
    drop.shows = vec2(shows, -5.0);
    drop.light = lamp_light(at) + sky_light(at) * 1.15;
    drop.seed = number;
    return drop;
}

