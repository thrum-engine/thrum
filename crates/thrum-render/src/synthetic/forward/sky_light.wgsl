fn ambient_irradiance(n: vec3<f32>, world_position: vec3<f32>, pixel_position: vec4<f32>) -> vec3<f32> {
    return ambient_source(n);
}
fn surface_open_sky(far_field: vec3f, n: vec3f) -> f32 { return 1.0; }
