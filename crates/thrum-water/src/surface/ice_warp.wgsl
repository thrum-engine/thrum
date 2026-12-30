
// Read the two components of a distortion in order, at the same scale.
// Each point still uses the four scalar hashes of the rain field.
fn ice_warp(point: vec2f, x: vec2f, y: vec2f) -> vec2f {
    var warp: vec2f;
    for (var i = 0u; i < 2u; i++) {
        let offset = select(x, y, i == 1u);
        warp[i] = rain_noise(point + offset) - 0.5;
    }
    return warp;
}
