// What a pixel of a drawn thing is made of: its row of the material table, and what its corners say of it.
struct MaterialRecord {
    base: vec4<f32>,
    emissive_cutoff: vec4<f32>,
    surface: vec4<f32>,
    flags: vec4<u32>,
    texture_layers: vec4<u32>,
    transmission: vec4<f32>,
}
