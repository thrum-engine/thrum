// Traced or unshadowed ground keeps the scene lighting path.
fn ground_shade_fast(plain: VertexOutput, surface: GroundSurface, front_facing: bool,
    shadowed: bool, world_dx: vec3<f32>, world_dy: vec3<f32>) -> vec4<f32> {
    var receiver = unshadowed_receiver(plain);
    if shadowed {
        receiver = ShadowReceiver(plain.world_position, world_dx, world_dy, plain.normal);
    }
    var material: MaterialRecord;
    material.base = vec4(1.0);
    material.surface = vec4(1.0);
    return shade_texels(plain, receiver, front_facing, shadowed, material,
        surface.normal,
        vec4(surface.colour, 1.0), vec4(surface.occlusion, surface.roughness, surface.metal, 1.0),
        vec4(0.0));
}
