const TRANSLUCENT_SUN_OFFSET_M: f32 = 0.02;
fn direct_brdf_translucent(base: vec3<f32>, metalness: f32, roughness: f32, n: vec3<f32>,
                           l: vec3<f32>, v: vec3<f32>, irradiance: vec3<f32>, h: vec3<f32>,
                           fresnel_power: f32, transmission: vec4<f32>) -> vec3<f32> {
    let co = clamp(dot(n, v), 0.0, 1.0);
    if co <= 0.0 { return vec3(0.0); }
    let t = clamp(transmission.w, 0.0, 1.0);
    let ci = dot(n, l);
    if ci > 0.0 {
        let ch = clamp(dot(n, h), 0.0, 1.0);
        let alpha = ggx_alpha(roughness);
        let a2 = alpha * alpha;
        let d_base = (1.0 - ch * ch) + ch * ch * a2;
        let d = a2 / (3.14159265359 * d_base * d_base);
        let f0 = mix(vec3(0.04), base, metalness);
        let fresnel = f0 + (vec3(1.0) - f0) * fresnel_power;
        let cosine_scale = max(ci, co);
        let ci_scaled = ci / cosine_scale;
        let co_scaled = co / cosine_scale;
        let smith_denominator = 2.0 * (ci_scaled * sqrt(a2 + (1.0 - a2) * co * co) + co_scaled * sqrt(a2 + (1.0 - a2) * ci * ci));
        let specular_cosine = d * fresnel * ci_scaled / smith_denominator;
        let diffuse = (1.0 - t) * (1.0 - metalness) * (vec3(1.0) - fresnel) * base / 3.14159265359;
        return (diffuse * ci + specular_cosine) * irradiance;
    }
    let ci_far = -ci;
    if t <= 0.0 || ci_far <= 0.0 { return vec3(0.0); }
    let f0 = mix(vec3(0.04), base, metalness);
    let fp_far = clamp(1.0 - ci_far, 0.0, 1.0);
    let fp_far2 = fp_far * fp_far;
    let fresnel_far = f0 + (vec3(1.0) - f0) * (fp_far2 * fp_far2 * fp_far);
    return t * (1.0 - metalness) * (vec3(1.0) - fresnel_far) * transmission.rgb * base / 3.14159265359 * ci_far * irradiance;
}
fn surface_brdf(base: vec3f, metalness: f32, roughness: f32, n: vec3f,
        l: vec3f, v: vec3f, irradiance: vec3f, h: vec3f, fresnel_power: f32,
        transmission: vec4f) -> vec3f {
    return direct_brdf_translucent(base,metalness,roughness,n,l,v,irradiance,h,fresnel_power,transmission);
}
fn material_transmission(material: MaterialRecord) -> vec4f { return material.transmission; }
fn back_light(n: vec3f, world_position: vec3f, pixel_position: vec4f, weight: f32) -> vec3f {
    // A quad reads the far side together, before the front-facing test.
    quad_enter(pixel_position);
    if quad_any(weight > 0.0) {
        return ambient_irradiance(-n,world_position,pixel_position);
    }
    return vec3(0.0);
}
