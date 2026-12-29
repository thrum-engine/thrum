fn aerial_uv(screen_position: vec4<f32>) -> vec2<f32> {
    return clamp(screen_position.xy * view_aux.viewport_inv_viewport.zw, vec2(0.0), vec2(1.0));
}
