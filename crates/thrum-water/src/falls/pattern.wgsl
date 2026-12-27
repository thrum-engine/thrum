// Sample the whitewater noise on a closed departure-time domain. Each
// octave has whole cells on the cascades' loop, so its value and slope meet.
fn sheet_sample(point: vec2f, span: f32, frequency: vec2f, offset: vec2f) -> vec3f {
    let period = max(1.0, floor(span * frequency.y + 0.5));
    let p = vec2(point.x * frequency.x, point.y * period / max(span, 0.001)) + offset;
    let tile = floor(p);
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    // Divide at the cell centre. A reciprocal rounded down by the
    // device must still wrap the first cell back to zero.
    let a = tile.y - floor((tile.y + 0.5) / period) * period;
    let b = select(a + 1.0, 0.0, a + 1.0 >= period);
    let low = vec2f(noise_hash(vec2(tile.x, a)), noise_hash(vec2(tile.x + 1.0, a)));
    let high = vec2f(noise_hash(vec2(tile.x, b)), noise_hash(vec2(tile.x + 1.0, b)));
    let values = mix(vec2f(low.x,high.x),vec2f(low.y,high.y),w.x);
    let slope = vec2f(mix(low.y - low.x, high.y - high.x, w.y),values.y - values.x);
    let rate = vec2f(frequency.x, period / max(span, 0.001));
    return vec3f(mix(values.x, values.y, w.y),slope * 6.0 * f * (1.0 - f) * rate);
}

fn sheet_noise(point: vec2f, span: f32, frequency: vec2f, offset: vec2f) -> f32 {
    return sheet_sample(point, span, frequency, offset).x;
}
