fn crest_support(rest: vec2<f32>, depth: f32, gain: f32, shape: CrestField, contact: f32) -> f32 {
    if SURF_CACHE_ENABLED { return 0.0; }
    return crest_weight(rest, depth, gain, shape) * (1.0 - contact);
}

// Where resolved modes reinforce each other, lift the crown of the drawn
// wave. The smooth shoulder preserves slope continuity at onset and at the
// displacement ceiling. Return the lift and its derivative in metres.
fn crest_crown(height: f32, rest: vec2<f32>, row: SurfaceRow, depth: f32, shape: CrestField, support: f32, contact: f32, basin: bool) -> vec2<f32> {
    // Sheltered water has little or no long-wave gain. Shape its admitted
    // short fetch waves using that row's own height scale, with no long
    // harmonic. Keep the lift out of the shore and prepared surf.
    let sheltered = 1.0 - smoothstep(0.06, 0.30, row.gains.x);
    let rms = clamp(0.25 * length(row.gains * water.heights), 0.001, shape.crown.x);
    let local_rms = mix(shape.crown.x, rms, sheltered);
    // Metre-scale fetch waves can steepen in a much shallower column
    // than the offshore modes. Reach full support above two metres and
    // taper back through the swash without adding long-band energy.
    let local_rise = crest_weight(rest, 16.0 * depth, 1.0, shape);
    let lake_gale = smoothstep(0.5, 0.98, shape.anchor_gain.w);
    if basin {
        // Raise the locally resolved crests without injecting an offshore
        // phase. The full shoulder fits in a fetch wave's height range.
        let scale = 1.0 / (1.5 * local_rms);
        let x = clamp((height - 0.35 * local_rms) * scale, 0.0, 1.0);
        let lift = 2.0 * local_rms * local_rise * lake_gale * (1.0 - contact) * sheltered;
        return lift * vec2(x * x * (3.0 - 2.0 * x), 6.0 * x * (1.0 - x) * scale);
    }
    let local_support = mix(support, 0.84 * local_rise * lake_gale * (1.0 - contact), sheltered);
    let factor = local_rms / shape.crown.x;
    return local_support * vec2(factor, 1.) * swell_rise(height / factor, shape);
}
