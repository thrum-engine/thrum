@group(1) @binding(24) var<uniform> ambient_frame: AmbientFrame;
@group(1) @binding(25) var ambient_history: texture_2d<f32>;

fn ambient_contact(input: VertexOutput) -> f32 {
    if ambient_frame.valid == 0u || input.history_valid == 0u { return 1.0; }
    let previous = input.current_clip + input.clip_delta;
    if previous.w <= 0.0 { return 1.0; }
    let screen = ambient_previous_pixel(input.position.xy, motion_vector(input), ambient_frame);
    let cell = ambient_cell(screen, ambient_frame);
    let lo = cell.low;
    let hi = cell.high;
    let a = textureLoad(ambient_history, lo, 0);
    let b = textureLoad(ambient_history, vec2(hi.x, lo.y), 0);
    let c = textureLoad(ambient_history, vec2(lo.x, hi.y), 0);
    let d = textureLoad(ambient_history, hi, 0);
    let z = previous.z / previous.w;
    let weights = ambient_cell_weights(cell, vec4(a.y, b.y, c.y, d.y), z);
    let weight_sum = weights.x + weights.y + weights.z + weights.w;
    let taps = vec4(a.x, b.x, c.x, d.x) * weights;
    let sum = taps.x + taps.y + taps.z + taps.w;
    contact_tap(lo, weights.x);
    contact_tap(vec2(hi.x, lo.y), weights.y);
    contact_tap(vec2(lo.x, hi.y), weights.z);
    contact_tap(hi, weights.w);
    if weight_sum > 1e-4 { return clamp(sum / weight_sum, 0.0, 1.0); }
    // No bilinear tap lies on this surface. That happens along silhouettes and
    // contacts at a reduced extent, where the nearest samples are the occluder's.
    // Take the closest-depth tap of the 4x4 neighbourhood instead of reporting
    // the surface unoccluded, which lit it as single bright pixels.
    var best = 1.0;
    var best_error = 0.05;
    for (var y = -1; y <= 2; y++) {
        for (var x = -1; x <= 2; x++) {
            let at = cell.first + vec2(x, y);
            if !ambient_in_bounds(at, cell.extent) { continue; }
            let sample = textureLoad(ambient_history, at, 0).xy;
            if sample.y <= 0.0 || z <= 0.0 { continue; }
            let error = abs(sample.y - z) / z;
            if error < best_error {
                best_error = error;
                best = clamp(sample.x, 0.0, 1.0);
            }
        }
    }
    return best;
}
