// One sampled array across all named views. Each camera contributes the
// display colour for a monitor and the pre-tone light for a window.
@group(2) @binding(7) var view_sheet: texture_2d_array<f32>;

fn display_in_world(uv: vec2<f32>, material: MaterialRecord, shaded: vec4<f32>) -> vec4<f32> {
    if (material.flags.x & 128u) == 0u { return shaded; }
    let size = vec2<f32>(vec2(material.flags.w & 65535u, material.flags.w >> 16u));
    let pixel = clamp(uv * size, vec2(0.5), size - 0.5);
    let at = pixel / vec2<f32>(textureDimensions(view_sheet));
    let slot = i32(material.flags.y * 2u + material.flags.z);
    let light = textureSampleLevel(view_sheet, material_sampler, at, slot, 0.0);
    // Windows carry the old camera storage scale in alpha. The display half
    // is already exposed. Give it one display white in the receiving eye.
    let scale = select(scene_storage_scale() * scene_exposure.y, scene_storage_scale() / max(light.a, 0.000001), material.flags.z != 0u);
    let rgb = light.rgb * scale * material.emissive_cutoff.rgb;
    return vec4(min(rgb, vec3(MAX_FINITE_HALF)), 1.0);
}
