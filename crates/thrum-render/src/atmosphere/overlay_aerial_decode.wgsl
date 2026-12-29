// Decode the stored solar term and apply the registered haze scale once.
fn aerial_radiance(scatter: vec3<f32>) -> vec3<f32> {
    return (scatter * (aerial_observer().sun_lux.w / SKY_LUT_GAIN) * aerial_observer().colour_brightness.rgb)
        * seen_brightness(aerial_observer(), scatter/SKY_LUT_GAIN) * chart_haze_scale();
}

fn composite_aerial(sample: AerialSample, surface: vec3<f32>, solar_scatter: vec3<f32>) -> vec3<f32> {
    return sample.transmission * surface + aerial_radiance(solar_scatter) + vec3(sample.night);
}
