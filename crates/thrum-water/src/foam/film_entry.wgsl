@group(1) @binding(0) var shore_depth: texture_depth_2d;

@vertex fn film_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let p = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment fn film_fragment(@builtin(position) pixel: vec4<f32>) -> Output {
    let uv = pixel.xy * view_aux.viewport_inv_viewport.zw;
    let depth = textureLoad(shore_depth, vec2<i32>(pixel.xy), 0);
    let clip = vec4(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), depth, 1.0);
    let homogeneous = view_aux.inverse_view_proj * clip;
    let ground = homogeneous.xyz / max(homogeneous.w, 1e-9);
    let plane = cross(dpdx(ground), dpdy(ground));
    let plane_length = length(plane);
    let bed_normal = select(vec3(0.0, 1.0, 0.0),
        plane * select(-1.0, 1.0, plane.y >= 0.0) / max(plane_length, 1e-15),
        plane_length > 1e-15);
    if depth < 1e-7 { discard; }
    return film_light(pixel, depth, ground, bed_normal);
}
