struct AmbientFrame {
    inverse: mat4x4<f32>,
    previous: mat4x4<f32>,
    camera: vec4<f32>,
    extent: vec2<u32>,
    jitter_delta: vec2<f32>,
    stride: u32,
    valid: u32,
    phase: u32,
    settle: u32,
    radius: f32,
    quality: u32,
    // Metres from the eye within which everything is held in front of it, or zero.
    hand: f32,
    padding: u32,
    written_extent: vec2<u32>,
    current_jitter: vec2<f32>,
}

fn ambient_previous_pixel(pixel: vec2<f32>, motion: vec2<f32>, frame: AmbientFrame) -> vec2<f32> {
    return (pixel + motion - frame.current_jitter)
        * (vec2<f32>(frame.written_extent) / vec2<f32>(frame.extent)) + frame.jitter_delta;
}

fn ambient_extent(frame: AmbientFrame) -> vec2<u32> {
    return (frame.extent + frame.stride - 1u) / frame.stride;
}

fn ambient_in_bounds(pixel: vec2<i32>, extent: vec2<u32>) -> bool {
    return all(pixel >= vec2(0)) && all(pixel < vec2<i32>(extent));
}

const AMBIENT_DEPTH_BAND: vec2<f32> = vec2(0.002, 0.018);

fn ambient_depth_weight(stored: f32, expected: f32) -> f32 {
    if stored <= 0.0 || expected <= 0.0 { return 0.0; }
    return 1.0 - smoothstep(AMBIENT_DEPTH_BAND.x, AMBIENT_DEPTH_BAND.y, abs(stored - expected) / expected);
}

// The four bilinear taps of the last picture in raster order. Clamp the loads to the part that was
// actually written, and give any tap that fell outside it zero weight. Repeating an edge instead
// would make an old contact survive a pan or change of render scale.
struct AmbientCell {
    first: vec2<i32>,
    low: vec2<i32>,
    high: vec2<i32>,
    extent: vec2<u32>,
    spatial: vec4<f32>,
}

fn ambient_cell(screen: vec2<f32>, frame: AmbientFrame) -> AmbientCell {
    let stride = f32(frame.stride);
    let offset = f32(frame.stride / 2u) + 0.5;
    let position = (screen - offset) / stride;
    let first = vec2<i32>(floor(position));
    let extent = (frame.written_extent + frame.stride - 1u) / frame.stride;
    let last = vec2<i32>(extent) - 1;
    let low = clamp(first, vec2(0), last);
    let high = clamp(first + 1, vec2(0), last);
    let a = low == first;
    let b = high == first + 1;
    let valid = vec4(a.x, b.x, a.x, b.x) & vec4(a.y, a.y, b.y, b.y);
    let part = fract(position);
    let rest = 1.0 - part;
    let weights = vec4(rest.x, part.x, rest.x, part.x) * vec4(rest.y, rest.y, part.y, part.y);
    return AmbientCell(first, low, high, extent, select(vec4(0.0), weights, valid));
}

fn ambient_cell_weights(cell: AmbientCell, stored: vec4<f32>, expected: f32) -> vec4<f32> {
    if expected <= 0.0 { return vec4(0.0); }
    let error = abs(stored - expected) / expected;
    let weight = 1.0 - smoothstep(vec4(AMBIENT_DEPTH_BAND.x), vec4(AMBIENT_DEPTH_BAND.y), error);
    return select(vec4(0.0), cell.spatial * weight, stored > vec4(0.0));
}

fn ambient_sample_pixel(texel: vec2<i32>, frame: AmbientFrame) -> vec2<i32> {
    return min(texel * i32(frame.stride) + i32(frame.stride / 2u), vec2<i32>(frame.extent) - 1);
}
