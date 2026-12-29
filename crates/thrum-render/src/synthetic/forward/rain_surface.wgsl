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
                            normal: vec3f, dx: vec3f, dy: vec3f, surface_class: u32) -> RainWetted {
    let field = wet_sample(at, facing, base, roughness, metalness);
    return rain_wetted(at, facing, field.material.rgb, metalness, field.material.w, normal, dx, dy,
        surface_class, field.coverage);
}
