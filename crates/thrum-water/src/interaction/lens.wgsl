fn wake_line(grid: vec2i, base: u32) -> vec3f {
    return vec3f(wake_neighbour(grid - vec2i(1, 0), base, 0u),
        wake_neighbour(grid, base, 0u), wake_neighbour(grid + vec2i(1, 0), base, 0u));
}

fn wake_weights(t: f32) -> vec3f {
    return vec3f(max(-t, 0.0), 1.0 - abs(t), max(t, 0.0));
}

// Average the same bilinear height over a camera footprint. Within one
// cell the mean equals the centre value. Across a grid line the extra
// area is a triangle of width (r - |offset|) and height that width times
// the slope change. Divide by the full width 2r, then apply on both axes.
// Half a cell per side bounds each axis to the nearest node and its two
// neighbours. The weights stay nonnegative and sum to one.
fn wake_cell_bias(point: vec2f, window: vec4f, base: u32, radius: f32) -> f32 {
    let grid = (point - window.xy) / window.z;
    if any(grid < vec2f(0.0)) || any(grid >= vec2f(f32(WAKE_SIDE - 1u))) { return 0.0; }
    let node = round(grid);
    let offset = grid - node;
    let r = min(0.5, radius / window.z);
    let overlap = max(vec2f(0.0), r - abs(offset));
    if all(overlap == vec2f(0.0)) { return 0.0; }
    let spread = overlap * overlap / (4.0 * r);
    let x = wake_weights(offset.x);
    let y = wake_weights(offset.y);
    let p = vec2i(node);
    let cells = mat3x3f(wake_line(p - vec2i(0, 1), base), wake_line(p, base),
        wake_line(p + vec2i(0, 1), base));
    let curvature = vec3f(1.0, -2.0, 1.0);
    return dot(x + spread.x * curvature, cells * (y + spread.y * curvature)) - dot(x, cells * y);
}

// Keep each endpoint on its own origin and the display clock of wake_channel.
fn wake_lens_bias(point: vec2f, radius: f32) -> f32 {
    if wake_settings.clocks.z == 0.0 || radius <= 0.0 { return 0.0; }
    let before = wake_cell_bias(point, wake_settings.origins[0], wake_settings.bases.x, radius)
        + wake_cell_bias(point, wake_settings.origins[1], wake_settings.bases.y, radius);
    let after = wake_cell_bias(point, wake_settings.origins[2], wake_settings.bases.z, radius)
        + wake_cell_bias(point, wake_settings.origins[3], wake_settings.bases.w, radius);
    var result = mix(before, after, clamp(wake_settings.clocks.x, 0.0, 1.0));
    if wake_settings.fine_clock.z != 0.0 {
        let f0 = wake_cell_bias(point, wake_settings.fine_origins[0], wake_settings.fine_bases.x, radius);
        let f1 = wake_cell_bias(point, wake_settings.fine_origins[1], wake_settings.fine_bases.y, radius);
        result += mix(f0, f1, clamp(wake_settings.fine_clock.x, 0.0, 1.0));
    }
    return result;
}

// The refined river height uses wake_at at a fixed world point. Its
// bilinear samples and both clocks are convex combinations. Bound the
// footprint by the highest supporting node on each contributing grid.
fn wake_window_ceiling(bounds: vec4f, window: vec4f, base: u32) -> f32 {
    let last = f32(WAKE_SIDE - 1u);
    let lo = (bounds.xy - window.xy) / window.z;
    let hi = (bounds.zw - window.xy) / window.z;
    if any(hi < vec2f(0.0)) || any(lo >= vec2f(last)) { return 0.0; }
    let first = vec2u(max(vec2f(0.0), floor(lo)));
    let end = vec2u(min(vec2f(last), floor(hi) + 1.0));
    // For a large near plane run the full lens cut.
    if any(end - first > vec2u(5u)) { return 1e30; }
    var upper = 0.0;
    for (var y = first.y; y <= end.y; y++) {
        for (var x = first.x; x <= end.x; x++) {
            upper = max(upper, wake_cell(vec2u(x, y), base, 0u));
        }
    }
    return upper;
}

fn wake_ceiling(bounds: vec4f) -> f32 {
    if wake_settings.clocks.z == 0.0 { return 0.0; }
    let pad = max(abs(bounds), vec4f(1.0)) * 0.000004;
    let area = bounds + pad * vec4f(-1.0, -1.0, 1.0, 1.0);
    let a = wake_window_ceiling(area, wake_settings.origins[0], wake_settings.bases.x)
        + wake_window_ceiling(area, wake_settings.origins[1], wake_settings.bases.y);
    let b = wake_window_ceiling(area, wake_settings.origins[2], wake_settings.bases.z)
        + wake_window_ceiling(area, wake_settings.origins[3], wake_settings.bases.w);
    var upper = max(a, b);
    if wake_settings.fine_clock.z != 0.0 {
        let c = wake_window_ceiling(area, wake_settings.fine_origins[0], wake_settings.fine_bases.x);
        let d = wake_window_ceiling(area, wake_settings.fine_origins[1], wake_settings.fine_bases.y);
        upper += max(c, d);
    }
    return upper * 1.00001;
}
