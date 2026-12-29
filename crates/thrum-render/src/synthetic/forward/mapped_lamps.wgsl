fn lamp_arrival(lamp: u32, own: bool, n: vec3f, l: vec3f, world_position: vec3f,
        geometric_normal: vec3f, arrives: vec3f, transmission: vec4f) -> vec3f {
    // The map also tests the other side of a leaf against intervening casters.
    let unasked = own || (dot(n,l) <= 0.0 && transmission.w <= 0.0);
    return arrives*lamp_seen(select(lamp,256u,unasked),world_position,geometric_normal,arrives);
}
