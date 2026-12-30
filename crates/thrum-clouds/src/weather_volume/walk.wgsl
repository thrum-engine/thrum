fn weather_far_heaped_key(point: vec3<f32>, footprint: f32, thresholds: vec2<f32>, single_key: bool) -> f32 {
    let local = point - vec3(weather_volume.far_grid.x, 0.0, weather_volume.far_grid.y);
    let bin = far_cloud_bin(local.xz);
    if !far_cloud_bin_valid(bin) { return 0.0; }
    let k = weather_volume.keys;
    if single_key {
        let key = select(0u, 1u, k.x > 0.5);
        let ext = select(k.y, k.z, k.x > 0.5);
        let v = far_cloud_profile(far_cloud_range(bin, key), local, footprint);
        return ext * weather_firm(v, thresholds);
    }
    let older = far_cloud_profile(far_cloud_range(bin, 0u), local, footprint);
    if k.x == 0.0 { return k.y * weather_firm(older, thresholds); }
    let newer = far_cloud_profile(far_cloud_range(bin, 1u), local, footprint);
    return mix(k.y * weather_firm(older, thresholds), k.z * weather_firm(newer, thresholds), k.x);
}

fn weather_far_heaped(point: vec3<f32>, footprint: f32, thresholds: vec2<f32>) -> f32 {
    return weather_far_heaped_key(point, footprint, thresholds, false);
}

fn weather_far_heaped_lazy(
    point: vec3<f32>, volume_point: vec3<f32>,
    shape: texture_3d<f32>, noise: sampler, phase: vec4<f32>, strength: f32,
    footprint: f32, coarse_only: bool, single_key: bool,
) -> f32 {
    let local = volume_point - vec3(weather_volume.far_grid.x, 0.0, weather_volume.far_grid.y);
    let bin = far_cloud_bin(local.xz);
    if !far_cloud_bin_valid(bin) { return 0.0; }
    let k = weather_volume.keys;
    if single_key {
        let key = select(0u, 1u, k.x > 0.5);
        let ext = select(k.y, k.z, k.x > 0.5);
        let v = far_cloud_profile(far_cloud_range(bin, key), local, footprint);
        if v <= 0.0 { return 0.0; }
        let thresholds = weather_thresholds(point, shape, noise, phase, strength, footprint, coarse_only, vec2(0.0, 1.0));
        return ext * weather_firm(v, thresholds);
    }
    let older = far_cloud_profile(far_cloud_range(bin, 0u), local, footprint);
    if k.x == 0.0 {
        if older <= 0.0 { return 0.0; }
        let thresholds = weather_thresholds(point, shape, noise, phase, strength, footprint, coarse_only, vec2(0.0, 1.0));
        return k.y * weather_firm(older, thresholds);
    }
    let newer = far_cloud_profile(far_cloud_range(bin, 1u), local, footprint);
    if older <= 0.0 && newer <= 0.0 { return 0.0; }
    let thresholds = weather_thresholds(point, shape, noise, phase, strength, footprint, coarse_only, vec2(0.0, 1.0));
    return mix(k.y * weather_firm(older, thresholds), k.z * weather_firm(newer, thresholds), k.x);
}
