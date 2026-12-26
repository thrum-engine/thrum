// Falling drops as streaks, near and far, and what they throw up where they land. A drop is worked out
// from its number and the clock, so nothing is kept: a box of drops goes along with the eye, and one that
// leaves it on one side comes in on the other.

struct Lamp { at_reach: vec4<f32>, light_outer: vec4<f32>, toward_inner: vec4<f32> }
struct Falling {
    // How a drop goes, in metres a second, and how hard it rains from 0 to 1.
    goes: vec4<f32>,
    // For each box: how far its drops have gone from the eye, within the box, and its side in metres.
    boxes: array<vec4<f32>, 3>,
    // How often each box has fallen its own height, and how many lamps there are.
    laps: vec4<u32>,
    // How far the wind has gone, a clock in seconds, and how tall a pixel is as a part of the picture.
    air: vec4<f32>,
    lamps: array<Lamp, 8>,
}
@group(2) @binding(0) var scene_depth: texture_depth_2d;
@group(3) @binding(0) var<uniform> falls: Falling;

const HALF_TURN: f32 = 3.14159265;
// Where the splashes begin among the instances. Each box of drops takes as many before them.
const BOX_DROPS: u32 = 16384u;
const SPLASHES: u32 = 49152u;
const VEIL: u32 = 65536u;
// What a metre of the hardest rain hides, more than a true one would, for a scene is a few hundred metres
// deep. The nearest metres are seen drop by drop.
const VEIL_HIDES: f32 = 0.0085;
const VEIL_NEAR: f32 = 30.0;
// Metres over the eye that hide the clouds.
const VEIL_HIGH: f32 = 70.0;
// How far round the eye they are thrown up, and how long one lasts.
const SPLASH_SIDE: f32 = 18.0;
const SPLASH_LIFE: f32 = 0.2;
const SPLASH_SIZE: f32 = 0.1;

struct Drop {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) local: vec2<f32>,
    // How much of it shows, and how old a splash is. A streak has -1 and the veil -2.
    @location(2) shows: vec2<f32>,
    @location(3) @interpolate(flat) light: vec3<f32>,
    // Which splash it is, or for the veil how much of each lamp's glow there is.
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

// Metres that a pixel is at a place so far ahead.
fn pixel_at(far: f32) -> f32 {
    let m = view.unjittered_view_proj;
    return 2.0 * max(far, 0.0) * falls.air.w / length(vec3(m[0].y, m[1].y, m[2].y));
}

// The light of the sky and the Sun that a drop sends on to the eye. It gathers the sky from all round.
fn sky_light(at: vec3<f32>) -> vec3<f32> {
    let from_eye = normalize(at - view.camera_xyz_time.xyz);
    let sky = 0.62 * late_ambient(at, vec3(0.0, 1.0, 0.0), 1.0) + 0.38 * late_ambient(at, vec3(0.0, -1.0, 0.0), 1.0);
    let sun = max(dot(from_eye, light.direction_to_light.xyz), 0.0);
    let through = sun_irradiance(at) * (0.06 + 0.5 * pow(sun, 6.0)) * (1.0 - 0.85 * falls.goes.w);
    return (sky + through) / HALF_TURN;
}

// The light of the lamps. A drop throws one that is behind it forward.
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

// Whether something stands between a place and the sky it rains from.
fn kept_off(at: vec3<f32>) -> bool {
    let metrics = shadows.rain_metrics;
    if distance(at, shadows.eye.xyz) >= metrics.x { return false; }
    let p = (shadows.rain_view_proj * vec4(at, 1.0)).xyz;
    let texel = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE);
    return rain_depth(vec2<i32>(floor(texel))) > p.z;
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
    // One that has fallen through comes down somewhere else.
    let high = rain_random(cell, 1u).x * side + falls.boxes[kind].y;
    let lap = falls.laps[kind] + u32(floor(high / side) + 8.0);
    let place = rain_random(cell, 2u + lap);
    let flat_at = place.xy * side + falls.boxes[kind].xz;
    let within = vec3(flat_at.x, high, flat_at.y);
    let away = within - side * floor(within / side) - 0.5 * side;
    let middle = eye + away;
    // The rain comes in curtains, which the wind drives along.
    let curtain = rain_noise((middle.xz - falls.air.xy) / 9.0);
    if place.z > falls.goes.w * (0.45 + 1.1 * curtain) { return nothing(); }
    let speed = length(falls.goes.xyz);
    let way = falls.goes.xyz / speed;
    let far = ahead(middle);
    if far <= 0.05 || kept_off(middle) { return nothing(); }
    let long = array(0.32, 0.55, 1.5)[kind];
    let wide = array(0.0022, 0.0045, 0.024)[kind];
    let dense = array(0.62, 0.5, 0.16)[kind];
    // Far ones are drawn as a few together, and the boxes pass into one another.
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
    let lands = rain_depth(vec2<i32>(floor(texel)));
    if metrics.x <= 0.0 || lands <= 0.0 || lands >= 1.0 { return nothing(); }
    let at = over + shadows.rain_from.xyz * ((lands - p.z) / metrics.z);
    let far = ahead(at);
    let off = distance(at, eye);
    let size = SPLASH_SIZE * (0.7 + 0.6 * place.z) ;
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

// How many of six places round each lamp the rain reaches, in four bits for each lamp.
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
    if number >= VEIL {
        var drop: Drop;
        drop.clip = vec4(corner, 0.5, 1.0);
        drop.shows = vec2(1.0, -2.0);
        drop.seed = lamps_in_rain();
        return drop;
    }
    if number >= SPLASHES { return splash(corner, number); }
    return streak(corner, number);
}

// A crown of drops that fly up and fall back, on a square one wide and one high from where the drop fell.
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
    // The sheet of water in the middle, which goes first.
    let rim = at / vec2(0.22 + 0.7 * life, 0.3);
    let sheet = (1.0 - smoothstep(0.6, 1.0, length(rim))) * (1.0 - smoothstep(0.0, 0.45, life));
    return max(cover * 0.9, sheet * 0.55) * (1.0 - smoothstep(0.75, 1.0, life));
}

// The rain between the eye and what the scene drew at a pixel, as one: it hides what is behind it, shines
// as the sky does and glows round a lamp. It comes in curtains.
fn veil(pixel: vec4<f32>, reached: u32) -> vec4<f32> {
    let eye = view.camera_xyz_time.xyz;
    let uv = pixel.xy * view_aux.viewport_inv_viewport.zw;
    let ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let deep = max(textureLoad(scene_depth, vec2<i32>(pixel.xy), 0), 1e-6);
    let h = view_aux.inverse_view_proj * vec4(ndc, deep, 1.0);
    let ray = h.xyz / h.w - eye;
    let far = length(ray);
    let way = ray / max(far, 1e-4);
    let hides = VEIL_HIDES * falls.goes.w;
    // No rain falls in a house, whether the eye is in it or looks through it.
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
    let cover = 1.0 - exp(-hides * falls_through * (0.55 + 0.4 * near_curtain + 0.5 * far_curtain));
    let at = eye + way * min(far, VEIL_NEAR);
    var glow = vec3(0.0);
    for (var index = 0u; index < falls.laps.w; index++) {
        let lamp = falls.lamps[index];
        let to = lamp.at_reach.xyz - eye;
        let along = clamp(dot(to, way), 0.0, far);
        let passes = eye + way * along;
        let off = max(distance(passes, lamp.at_reach.xyz), 0.12);
        let wet = f32((reached >> (4u * index)) & 15u) / 6.0;
        if off >= lamp.at_reach.w || wet == 0.0 { continue; }
        let toward = (passes - lamp.at_reach.xyz) / off;
        let beam = clamp((dot(toward, lamp.toward_inner.xyz) - lamp.light_outer.w)
            / max(lamp.toward_inner.w - lamp.light_outer.w, 1e-4), 0.0, 1.0);
        let ends = 1.0 - off / lamp.at_reach.w;
        let path = atan((far - along) / off) + atan(along / off);
        glow += lamp.light_outer.rgb * (wet * beam * ends * ends * hides * path / off);
    }
    return vec4(0.8 * sky_light(at) * cover + glow / (5.0 * HALF_TURN), cover);
}

@fragment fn drop_fragment(drop: Drop) -> Output {
    let reach = max(length(dpdx(drop.local)), length(dpdy(drop.local)));
    let life = drop.shows.y;
    if life < -1.5 {
        let veiled = veil(drop.clip, drop.seed);
        return Output(vec4(veiled.rgb * scene_storage_scale(), veiled.a), vec4(0.0), vec4(0.0));
    }
    var cover: f32;
    if life >= 0.0 {
        if drop.local.y < 0.0 { discard; }
        cover = crown(drop.local, life, drop.seed, 0.6 * reach);
    } else {
        let edge = 1.0 - drop.local.x * drop.local.x;
        // Faint at its upper end, where it was longest ago.
        cover = edge * smoothstep(-1.0, -0.2, -drop.local.y) * smoothstep(1.0, 0.9, abs(drop.local.y));
    }
    let deep = textureLoad(scene_depth, vec2<i32>(drop.clip.xy), 0);
    if deep > drop.clip.z { discard; }
    cover *= drop.shows.x;
    if cover < 0.003 { discard; }
    let air = late_air(drop.world, drop.clip);
    let colour = ((drop.light + sky_light(drop.world)) * air.transmission + air.scatter) * scene_storage_scale();
    return Output(vec4(colour * cover, cover), vec4(0.0), vec4(cover, 0.0, 0.0, cover));
}
