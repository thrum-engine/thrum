struct RainWetted {
    base: vec3<f32>,
    metalness: f32,
    roughness: f32,
    normal: vec3<f32>,
    snow: f32,
    ice: f32,
    fresnel_scale: f32,
}

fn evaluate_weather_surface(at: vec3f, facing: vec3f, base: vec3f, metalness: f32, roughness: f32,
                            normal: vec3f, _dx: vec3f, _dy: vec3f, _surface_class: u32) -> RainWetted {
    let field = wet_sample(at, facing, base, roughness, metalness);
    return RainWetted(field.material.rgb, metalness, field.material.w, normal, 0.0, 0.0, 1.0);
}

fn evaluate_weather_light(_at: vec3f, _facing: vec3f, _base: vec3f, _metalness: f32,
                          _roughness: f32, _n: vec3f, _v: vec3f, _snow: f32,
                          _sun_factor: f32, _raw_sun: vec3f) -> vec3f {
    return vec3(0.0);
}
