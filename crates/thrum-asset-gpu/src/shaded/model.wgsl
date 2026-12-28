// Models under shaded.wgsl, after model.wgsl: their own materials, read as ever.
struct ShadedOwn { material: MaterialRecord, normal: vec3<f32>, }

fn shaded_own(input: ShadedVertex) -> ShadedOwn {
    scene_exposure = vec4(1.0);
    let plain = shaded_plain(input);
    let own = model_surface(plain);
    var material = own.material;
    let base = textureSampleBias(base_textures, material_sampler, input.uv,
        i32(material.texture_layers.x), view.mip_bias);
    let emissive = textureSampleBias(emissive_textures, material_sampler, input.uv,
        i32(material.texture_layers.w), view.mip_bias);
    material.base = vec4(material.base.rgb * base.rgb, 1.0);
    let open = textureSampleBias(orm_textures, material_sampler, input.uv,
        i32(material.texture_layers.z), view.mip_bias).r;
    material.surface.x *= open;
    material.emissive_cutoff = vec4(material.emissive_cutoff.rgb * emissive.rgb, 0.0);
    return ShadedOwn(material, own.normal);
}
