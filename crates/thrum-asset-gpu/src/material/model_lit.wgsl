// The light on a model's own material, after model.wgsl and the scene's shared shading.
fn shade_model(input: VertexOutput, receiver: ShadowReceiver, front_facing: bool,
               shadowed: bool) -> vec4<f32> {
    let surface = model_surface(input);
    return shade_material(input, receiver, front_facing, shadowed, surface.material,
        surface.normal);
}
