struct WetSample { material: vec4f, coverage: u32 }
fn wet_sample(_at: vec3f, _facing: vec3f, base: vec3f, roughness: f32, _metalness: f32) -> WetSample {
    return WetSample(vec4(base, roughness), 0u);
}
