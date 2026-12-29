fn surface_brdf(base: vec3f, metalness: f32, roughness: f32, n: vec3f,
        l: vec3f, v: vec3f, irradiance: vec3f, h: vec3f, fresnel_power: f32,
        transmission: vec4f) -> vec3f {
    return direct_brdf(base,metalness,roughness,n,l,v,irradiance,h,fresnel_power);
}
fn material_transmission(material: MaterialRecord) -> vec4f { return vec4(1.0,1.0,1.0,0.0); }
