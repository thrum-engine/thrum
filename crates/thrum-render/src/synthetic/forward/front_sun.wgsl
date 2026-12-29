fn transmitted_sun(input: VertexOutput, receiver: ShadowReceiver, normal: vec3f,
        shadowed: bool, submerged: bool, sun_factor: f32, transmission: vec4f) -> f32 {
    return sun_factor;
}
