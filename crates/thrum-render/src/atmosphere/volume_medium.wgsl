@group(0) @binding(16) var medium_coefficients: texture_2d_array<f32>;

fn medium_cell(xy: vec2<i32>, layer: u32, reproj: VolumeReproj) -> vec4<f32> {
    if layer >= VOLUME_NEAR_LAYERS { return vec4(0.0); }
    let fresh = textureLoad(medium_coefficients, xy, i32(layer), 0);
    var coefficients = fresh;
    if reproj.valid && reproj.distance < VOLUME_NEAR_DISTANCE {
        let low = i32(floor(reproj.coord));
        let high = min(low + 1, i32(VOLUME_NEAR_LAYERS - 1u));
        let old_low = textureSampleLevel(history_lo, lut_sampler, reproj.uv, i32(VOLUME_INTERVALS) + low, 0.0).x;
        let old_high = textureSampleLevel(history_lo, lut_sampler, reproj.uv, i32(VOLUME_INTERVALS) + high, 0.0).x;
        // Reproject extinction only. The solar kernel and ambient source
        // depend on this submission's incident light, even at small Sun steps.
        coefficients.x = mix(fresh.x, mix(old_low, old_high, fract(reproj.coord)), 0.40);
    }
    textureStore(history_lo_out, xy, i32(VOLUME_INTERVALS + layer), vec4(coefficients.x, 0.0, 0.0, 0.0));
    return coefficients;
}
