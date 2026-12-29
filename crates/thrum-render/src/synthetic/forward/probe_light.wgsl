fn ambient_irradiance(n: vec3<f32>, world_position: vec3<f32>, pixel_position: vec4<f32>) -> vec3<f32> {
    let middle = quad_surface(world_position, n, probe_volume.eye.xyz, pixel_position);
    return probe_irradiance(middle.position, middle.normal, probe_volume.eye.xyz, ambient_source(n));
}
fn surface_open_sky(far_field: vec3f, n: vec3f) -> f32 {
    return probe_open_sky(far_field,ambient_source(n));
}
