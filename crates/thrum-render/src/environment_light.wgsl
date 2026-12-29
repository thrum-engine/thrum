struct WeatherFrame {
    // What stands in the way of the rain near the eye, seen along the drops. Its
    // metrics follow the cascade convention. Zero radius lets all of it through.
    rain_view_proj: mat4x4<f32>,
    rain_metrics: vec4<f32>,
    // Which way precipitation comes from (xyz) and dry dust intensity (w).
    rain_from: vec4<f32>,
    // Wetness (x), rain intensity (y), clock seconds (z), air temperature C (w).
    rain_state: vec4<f32>,
    // Snow cover (x), ice cover (y), active melt/thaw (z), weather detail tier 0..3 (w).
    weather_surface: vec4<f32>,
    // Mean wind xz in m/s (xy), wrapped wind travel xz in m (zw).
    weather_wind: vec4<f32>,
    // Active lightning strike position (xyz) and flash intensity (w).
    weather_flash: vec4<f32>,
}

struct EnvironmentLight {
    horizontal_irradiance: vec4<f32>,
    sky_diffuse: array<vec4<f32>,9>,
    weather: WeatherFrame,
}

// Flash photometry follows daylight even when the scene supplies only constant ambient light.
// Zero in w means no sky product. A valid black sky must stay black.
fn flash_day_share(horizontal:vec4f, ambient:vec3f) -> f32 {
    let source = select(ambient, horizontal.rgb, horizontal.w != 0.0);
    return smoothstep(2.0, 600.0, dot(source, vec3(0.2126, 0.7152, 0.0722)));
}
