fn sun_irradiance(world_position: vec3<f32>) -> vec3<f32> {
    return light.irradiance.rgb;
}

fn plain_diffuse(base: vec3f, metalness: f32, n: vec3f, ao: f32, world_position: vec3f,
        pixel_position: vec4f, transmission: vec4f) -> vec3f {
    let t = clamp(transmission.w, 0.0, 1.0);
    let near = ambient_irradiance(n,world_position,pixel_position);
    let behind = back_light(n,world_position,pixel_position,t);
    return (1.0-t)*ao*(1.0-metalness)*base*near/3.14159265359
         + t*transmission.rgb*ao*(1.0-metalness)*base*behind/3.14159265359;
}
fn indirect_radiance(base: vec3<f32>, metalness: f32, roughness: f32,
                     n: vec3<f32>, v: vec3<f32>, ao: f32,
                     world_position: vec3<f32>, pixel_position: vec4<f32>) -> vec3<f32> {
    return surface_indirect(base,metalness,roughness,n,v,ao,world_position,pixel_position,vec4(1.0,1.0,1.0,0.0));
}
fn surface_indirect(base: vec3<f32>, metalness: f32, roughness: f32,
                     n: vec3<f32>, v: vec3<f32>, ao: f32,
                     world_position: vec3<f32>, pixel_position: vec4<f32>, transmission: vec4f) -> vec3<f32> {
    let diffuse = plain_diffuse(base,metalness,n,ao,world_position,pixel_position,transmission);
    return diffuse + plain_gloss(base,metalness,roughness,n,v,ao,world_position,pixel_position);
}

fn aerial_colour(colour: vec3<f32>, world_position: vec3<f32>, screen_position: vec4<f32>) -> vec3<f32> {
    return colour;
}
