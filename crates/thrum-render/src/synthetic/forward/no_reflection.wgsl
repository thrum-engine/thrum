fn reflected_light(world_position: vec3f, n: vec3f, v: vec3f, ray: vec3f, roughness: f32, pixel_position: vec4f) -> vec4f {
    return vec4(0.0);
}
fn plain_gloss(base: vec3f, metalness: f32, roughness: f32, n: vec3f, v: vec3f,
        ao: f32, world_position: vec3f, pixel_position: vec4f) -> vec3f {
    return vec3(0.0);
}
