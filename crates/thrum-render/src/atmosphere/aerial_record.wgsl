// Cumulative in-scatter (RGB; alpha is the Sun's single-scattered luminance) and
// transmission from the camera to `distance` along this pixel's froxel column,
// still at the volume's SKY_LUT_GAIN storage scale.
struct AerialSample {
    scatter: vec4<f32>,
    transmission: vec3<f32>,
    night: f32,
}
