struct SprayParcel {
    origin_time: vec4<f32>,
    drift_cover_seed: vec4<f32>,
}

// Below 448 are crest, impact and ordinary contact parcels. A free
// bow fan stores launch speed like a strike. The attached sheet uses
// the higher range to identify adjacent stations in the hull bank.
const BOW_FAN = 448.0;

// Shallowest stream in metres that a driven bow turns into spray.
const BOW_STREAM = 0.05;

// Dynamic pressure from the air disturbs the thin sheet at
// sqrt(rho_air / rho_water) times the relative speed. Give it
// about one and a half stream thicknesses to break up. Both the
// connected surface and the free spray use the same release time.
fn bow_breakup(relative: vec2<f32>, lift: f32) -> f32 {
    let speed = length(vec3(relative, lift));
    return 1.55 * BOW_STREAM / max(0.001, sqrt(1.225 / 1000.) * speed);
}
