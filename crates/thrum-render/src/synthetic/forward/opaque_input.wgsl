
// Shared by scene materials and opaque contributions. Keep the indirect
// term in the light step. Contact cannot darken direct light or emission.
fn opaque_radiance(input: VertexOutput, surface_base: vec3<f32>, metalness: f32, roughness: f32,
                   n: vec3<f32>, v: vec3<f32>, surface_ao: f32, sun: vec3<f32>,
                   emission: vec3<f32>, submerged: bool) -> vec4<f32> {
    return surface_radiance(input, surface_base, metalness, roughness, n, v, surface_ao,
        sun, emission, submerged, vec4(1.0, 1.0, 1.0, 0.0));
}

fn surface_radiance(input: VertexOutput, surface_base: vec3<f32>, metalness: f32, roughness: f32,
                   n: vec3<f32>, v: vec3<f32>, surface_ao: f32, sun: vec3<f32>,
                   emission: vec3<f32>, submerged: bool, transmission: vec4f) -> vec4<f32> {
    remember_reflection(input);
