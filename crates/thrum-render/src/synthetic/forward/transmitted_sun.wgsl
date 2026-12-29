fn transmitted_sun(input: VertexOutput, receiver: ShadowReceiver, normal: vec3f,
        shadowed: bool, submerged: bool, sun_factor: f32, transmission: vec4f) -> f32 {
    if transmission.w > 0.0 && dot(-normal, light.direction_to_light.xyz) > 0.0 && shadowed && !submerged {
        let far_receiver = ShadowReceiver(
            receiver.position + light.direction_to_light.xyz * TRANSLUCENT_SUN_OFFSET_M,
            receiver.dx, receiver.dy, -normal);
        return sun_visibility(input, far_receiver);
    }
    return sun_factor;
}
