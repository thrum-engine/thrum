// When there are no probes, approximate valley occlusion and snow bounce.
fn weather_ambient_scale(n: vec3f) -> f32 {
    let up = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
    let horizon = mix(0.68, 0.85, up);
    let snow = clamp(environment_light.weather.weather_surface.x, 0.0, 1.0);
    let snow_bounce_fix = mix(1.0, 0.45, snow * (1.0 - up));
    let cloud = select(0.0, clamp(environment_light.sky_diffuse[4].w, 0.0, 1.0),
        environment_light.sky_diffuse[2].w != 0.0);
    return horizon * snow_bounce_fix * mix(1.0, 0.93, snow * cloud);
}
fn ambient_irradiance(n: vec3f, world_position: vec3f, pixel_position: vec4f) -> vec3f {
    return ambient_source(n) * weather_ambient_scale(n);
}
fn surface_open_sky(far_field: vec3f, n: vec3f) -> f32 {
    let luminance = vec3(0.2126, 0.7152, 0.0722);
    let sky_lum = dot(ambient_source(n), luminance);
    if sky_lum <= 1e-4 { return 1.0; }
    return clamp(dot(far_field, luminance) / sky_lum, 0.0, 1.0);
}
