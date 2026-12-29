fn film_light(pixel: vec4f, depth: f32, ground: vec3f, bed_normal: vec3f) -> Output {
    let standing_ground = film_world(pixel.xy, depth);
    let normal = film_normal(pixel.xy, standing_ground);
    let wet = ground_wetness_footprint(standing_ground, normal, film_footprint(standing_ground, normal));
    if wet.hollows_ground {
        if wet.cover <= 0.0 { discard; }
        return standing_film(pixel.xy, standing_ground, normal, wet);
    }
    return shore_light(ground, bed_normal, pixel.xy * view_aux.viewport_inv_viewport.zw);
}
