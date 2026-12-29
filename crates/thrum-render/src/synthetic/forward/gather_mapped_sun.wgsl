fn receiver_gap(receiver: CascadeReceiver, texel: vec2<f32>, size: f32,
    phase: vec2<f32>, depth: f32) -> f32 {
    if depth <= 0.0 || depth <= receiver.depth + receiver.epsilon { return 0.0; }
    let uv = (texel + 0.5 + phase) / size;
    let delta = uv - receiver.uv;
    let gap = depth - receiver.depth - min(dot(receiver.gradient, delta), receiver.highest);
    let tolerance = receiver.epsilon + receiver.tolerance_per_uv * length(delta);
    if gap <= max(receiver.bias, tolerance) { return 0.0; }
    return gap / receiver.metres_to_depth;
}

fn caster_gap(index: u32, receiver: CascadeReceiver, texel: vec2<i32>, size: f32,
    phase: vec2<f32>) -> f32 {
    let depth = textureLoad(shadow_maps, texel, i32(index), 0);
    return receiver_gap(receiver, vec2<f32>(texel), size, phase, depth);
}

// The Sun's dedicated sampler clamps to the edge of the map. A gather on the rim therefore
// repeats the edge texels, just as clamping the two ends of the cell does for the receiver plane.
// Gather order is bottom-left, bottom-right, top-right, top-left. Work in raster order throughout.
fn caster_cell_gaps(layer: u32, receiver: CascadeReceiver, first: vec2<f32>, size: f32,
    phase: vec2<f32>) -> vec4<f32> {
    let depths = textureGather(shadow_maps, shadow_filter_sampler, (first + 1.0) / size, i32(layer)).wzxy;
    let above = depths > vec4(max(0.0, receiver.depth + receiver.epsilon));
    if !any(above) { return vec4(0.0); }

    // The four receiver_gap comparisons use only two coordinates along each axis.
    let extent = vec2(size - 1.0);
    let lo = clamp(first, vec2(0.0), extent);
    let hi = clamp(first + 1.0, vec2(0.0), extent);
    let a = (lo + 0.5 + phase) / size - receiver.uv;
    let b = (hi + 0.5 + phase) / size - receiver.uv;
    let x = vec4(a.x, b.x, a.x, b.x);
    let y = vec4(a.y, a.y, b.y, b.y);
    let rise = receiver.gradient.x * x + receiver.gradient.y * y;
    let gap = depths - receiver.depth - min(rise, vec4(receiver.highest));
    let tolerance = receiver.epsilon + receiver.tolerance_per_uv * sqrt(x * x + y * y);
    let blocked = above & (gap > max(vec4(receiver.bias), tolerance));
    return select(vec4(0.0), gap / receiver.metres_to_depth, blocked);
}

fn filter_cell(layer: u32, receiver: CascadeReceiver, first: vec2<f32>, size: f32,
    lower: f32, upper: f32, phase: vec2<f32>) -> vec4<f32> {
    let gaps = caster_cell_gaps(layer, receiver, first, size, phase);
    let lit = select(gaps > vec4(upper), vec4(true), gaps <= vec4(lower));
    return select(vec4(0.0), vec4(1.0), lit);
}

// For the minimum footprint each map texel is integrated once. Fractional
// footprint coverage keeps the ramp continuous across the snapped raster.
fn contact_filter(layer: u32, receiver: CascadeReceiver, size: f32, lower: f32, upper: f32,
    phase: vec2<f32>) -> f32 {
    let centre = receiver.uv * size - phase;
    let lo = centre - SUN_MIN_FILTER_RADIUS;
    let hi = centre + SUN_MIN_FILTER_RADIUS;
    let first = floor(lo);
    var lit = 0.0;
    for (var y = 0u; y < 4u; y += 2u) {
        let row = first + vec2(0.0, f32(y));
        let left = filter_cell(layer, receiver, row, size, lower, upper, phase);
        let right = filter_cell(layer, receiver, row + vec2(2.0, 0.0), size, lower, upper, phase);
        let weight_x = max(vec4(0.0),
            min(vec4(hi.x), first.x + vec4(1.0, 2.0, 3.0, 4.0)) -
            max(vec4(lo.x), first.x + vec4(0.0, 1.0, 2.0, 3.0)));
        let weight_y = max(vec2(0.0),
            min(vec2(hi.y), row.y + vec2(1.0, 2.0)) - max(vec2(lo.y), row.y + vec2(0.0, 1.0)));
        // Accumulate in the original raster order.
        let top = (weight_x * weight_y.x) * vec4(left.xy, right.xy);
        let bottom = (weight_x * weight_y.y) * vec4(left.zw, right.zw);
        lit += top.x;
        lit += top.y;
        lit += top.z;
        lit += top.w;
        lit += bottom.x;
        lit += bottom.y;
        lit += bottom.z;
        lit += bottom.w;
    }
    let width = 2.0 * SUN_MIN_FILTER_RADIUS;
    return lit / (width * width);
}

fn filter_outline(layer: u32, receiver: CascadeReceiver, size: f32, radius: f32,
    lower: f32, upper: f32, phase: vec2<f32>) -> f32 {
    if radius <= SUN_MIN_FILTER_RADIUS {
        return contact_filter(layer, receiver, size, lower, upper, phase);
    }
    var visible = 0.0;
    // Nine bilinear taps spread the minimum footprint over neighbouring texels.
    for (var tap = 0u; tap < 9u; tap++) {
        let offset = select(SHADOW_DISK[(tap * 4u + 1u) % 32u], vec2(0.0), tap == 0u);
        let pixel = receiver.uv * size + offset * radius - phase - 0.5;
        let first = floor(pixel);
        let blend = fract(pixel);
        let lit = filter_cell(layer, receiver, first, size, lower, upper, phase);
        let inverse = 1.0 - blend;
        let weights = vec4(inverse.x * inverse.y, blend.x * inverse.y,
                           inverse.x * blend.y, blend.x * blend.y);
        let coverage = weights * lit;
        visible += coverage.x;
        visible += coverage.y;
        visible += coverage.z;
        visible += coverage.w;
    }
    return visible / 9.0;
}
