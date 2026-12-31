fn remember_reflection(input: VertexOutput) {
    if input.history_valid != 0u {
        reflection_own_motion = input.current_clip + input.clip_delta
            - view.previous_view_proj * vec4(input.world_position, 1.0);
    }
}
fn reflected_light(world_position: vec3f, n: vec3f, v: vec3f, ray: vec3f, roughness: f32, pixel_position: vec4f) -> vec4f {
    return screen_reflection(world_position, n, v, ray, roughness, pixel_position);
}
fn plain_gloss(base: vec3f, metalness: f32, roughness: f32, n: vec3f, v: vec3f,
        ao: f32, world_position: vec3f, pixel_position: vec4f) -> vec3f {
    let nov = max(dot(n, v), 0.0);
    let f0 = mix(vec3(0.04), base, metalness);
    let f1 = 1.0 - nov;
    let f2 = f1 * f1;
    let fresnel = f0 + (vec3(1.0) - f0) * (f2 * f2 * f1);
    let ssr = reflected_light(world_position, n, v, reflect(-v,n), roughness, pixel_position);
    return ao * ssr.a * ssr.rgb * fresnel;
}
