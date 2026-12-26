// Rings on level water under falling drops, for puddles and for lakes. Whoever uses them declares
// `shadows`, which holds how hard it rains and a clock.

// Metres between the drops of one layer of rings, how long a ring lives and how thick it is.
const RAIN_RING_CELL: f32 = 0.21;
const RAIN_RING_LIFE: f32 = 0.65;
const RAIN_RING_WIDTH: f32 = 0.0075;

fn rain_random(cell: vec2<i32>, turn: u32) -> vec3<f32> {
    var v = vec3(bitcast<u32>(cell.x), bitcast<u32>(cell.y), turn) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v = v ^ (v >> vec3(16u));
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v >> vec3(8u)) / 16777216.0;
}

fn rain_noise(at: vec2<f32>) -> f32 {
    let first = floor(at);
    let part = at - first;
    let s = part * part * (3.0 - 2.0 * part);
    let c = vec2<i32>(first);
    return mix(mix(rain_random(c, 7u).x, rain_random(c + vec2(1, 0), 7u).x, s.x),
        mix(rain_random(c + vec2(0, 1), 7u).x, rain_random(c + vec2(1, 1), 7u).x, s.x), s.y);
}

// The slope of level water under falling drops, and beside it how rough the rings leave it that are too
// far off to be seen one by one. `footprint` is the size of a pixel on the water, in metres.
fn rain_rings(at: vec2<f32>, footprint: f32) -> vec3<f32> {
    let falling = shadows.rain_state.y;
    if falling <= 0.0 { return vec3(0.0); }
    let seen = 1.0 - smoothstep(0.35, 1.6, footprint / RAIN_RING_WIDTH);
    let unseen = 0.24 * sqrt(falling) * (1.0 - seen);
    var slope = vec2(0.0);
    if seen > 0.0 {
        for (var layer = 0u; layer < 4u; layer++) {
            let angle = 0.7 + 1.9 * f32(layer);
            let across = vec2(cos(angle), sin(angle));
            let along = vec2(-across.y, across.x);
            let turned = vec2(dot(at, across), dot(at, along)) / RAIN_RING_CELL + 17.3 * f32(layer);
            let cell = vec2<i32>(floor(turned));
            let clock = shadows.rain_state.z / RAIN_RING_LIFE + rain_random(cell, layer).x;
            let drop = rain_random(cell, layer + 4u * u32(clock) + 4u);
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
