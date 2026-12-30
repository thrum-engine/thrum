// Rings on level water under falling drops, plus shared hash/noise/Voronoi helpers for
// puddles, snow drifts, frozen ice fractures, and water freezing. Whoever uses them declares
// `shadows`, which holds precipitation, surface weather, wind, and clock state.

// Metres between the drops of one layer of rings, how long a ring lives and how thick it is.
const RAIN_RING_CELL: f32 = 0.34;
const RAIN_RING_LIFE: f32 = 0.65;
const RAIN_RING_WIDTH: f32 = 0.013;

// Each component mixes in the preceding result, in x, y, z order.
fn rain_scramble(v: vec3<u32>) -> vec3<u32> {
    let x = v.x + v.y * v.z;
    let y = v.y + v.z * x;
    let z = v.z + x * y;
    return vec3(x, y, z);
}

fn rain_random(cell: vec2<i32>, turn: u32) -> vec3<f32> {
    let seed = vec3(bitcast<u32>(cell.x), bitcast<u32>(cell.y), turn) * 1664525u + 1013904223u;
    let first = rain_scramble(seed);
    let last = rain_scramble(first ^ (first >> vec3(16u)));
    return vec3<f32>(last >> vec3(8u)) / 16777216.0;
}

fn rain_noise(at: vec2<f32>) -> f32 {
    let first = floor(at);
    let part = at - first;
    let s = part * part * (3.0 - 2.0 * part);
    let c = vec2<i32>(first);
    // Read left to right on each row. The same hash serves all four
    // corners without four inlined copies at every use of this noise.
    var h: vec4<f32>;
    for (var i = 0u; i < 4u; i++) {
        let corner = c + vec2<i32>(vec2(i & 1u, i >> 1u));
        h[i] = rain_random(corner, 7u).x;
    }
    return mix(mix(h.x, h.y, s.x), mix(h.z, h.w, s.x), s.y);
}

// 2D Voronoi returning (distance to nearest plate boundary, cell hash 0..1) for crystalline
// ice stress fractures and frost plates.
fn weather_voronoi(p: vec2<f32>) -> vec2<f32> {
    let base = vec2<i32>(floor(p));
    let local = fract(p);
    var d1 = 8.0;
    var d2 = 8.0;
    var id = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let cell = base + vec2(dx, dy);
            let h = rain_random(cell, 41u);
            let pt = vec2(f32(dx), f32(dy)) + 0.15 + 0.70 * h.xy - local;
            let d = dot(pt, pt);
            if d < d1 {
                d2 = d1;
                d1 = d;
                id = h.z;
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    return vec2(sqrt(d2) - sqrt(d1), id);
}

// The slope of level water under falling drops, and beside it how rough the rings leave it that are too
// far off to be seen one by one. `footprint` is the size of a pixel on the water, in metres.
fn rain_rings(at: vec2<f32>, footprint: f32) -> vec3<f32> {
    let falling = environment_light.weather.rain_state.y * (1.0 - smoothstep(0.12, 0.55, environment_light.weather.weather_surface.y));
    if falling <= 0.0 { return vec3(0.0); }
    let seen = 1.0 - smoothstep(0.5, 2.4, footprint / RAIN_RING_WIDTH);
    let unseen = 0.24 * sqrt(falling) * (1.0 - seen);
    var slope = vec2(0.0);
    if seen > 0.0 {
        let layers = select(3u, 5u, environment_light.weather.weather_surface.w >= 1.0);
        for (var layer = 0u; layer < layers; layer++) {
            let angle = 0.7 + 1.9 * f32(layer);
            let across = vec2(cos(angle), sin(angle));
            let along = vec2(-across.y, across.x);
            let turned = vec2(dot(at, across), dot(at, along)) / RAIN_RING_CELL + 17.3 * f32(layer);
            let cell = vec2<i32>(floor(turned));
            let clock = environment_light.weather.rain_state.z / RAIN_RING_LIFE + rain_random(cell, layer).x;
            let drop = rain_random(cell, layer + 5u * u32(clock) + 5u);
            // A light rain leaves most places alone at any moment.
            if drop.z > 0.15 + 0.85 * sqrt(falling) { continue; }
            let age = fract(clock);
            let centre = 0.32 + 0.36 * drop.xy;
            let away = (turned - vec2<f32>(cell) - centre) * RAIN_RING_CELL;
            let distance = max(length(away), 1e-4);
            // A ring is over before it comes to the edge of its cell.
            let radius = age * 0.3 * RAIN_RING_CELL;
            let x = (distance - radius) / RAIN_RING_WIDTH;
            let wave = sin(2.2 * x) * exp(-0.55 * x * x) * (1.0 - age) * (1.0 - age);
            let way = away / distance;
            slope += (way.x * across + way.y * along) * wave * 0.9;
        }
    }
    return vec3(slope * seen, unseen);
}
