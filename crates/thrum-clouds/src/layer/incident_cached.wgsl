// In a sparse sky without placed shapes every lit point uses the
// valley cache. A blend uses the same Sun depth in both lighting models.
fn cloud_incident(p: CloudLightPoint, cache: CloudLightCacheSample, cached: bool,
                  held_sun: ptr<function, vec2<f32>>) -> CloudIncident {
    var sun = vec2(0.0);
    var shared_sun = -1.0;
    if p.direct {
        sun = cloud_valley_low_cached(p.world, p.point, cache, p.at, p.twilight, p.refine_light);
        shared_sun = sun.x;
    }
    let vertical = select(p.column_depths, max(p.column_depths, sun * vec2(0.6, 0.35)), p.sparse);
    return CloudIncident(sun, vec3(sun, 1.0), p.solar, vertical, vec2(0.0), shared_sun);
}

fn cloud_low_sky(p: CloudLightPoint, cache: CloudLightCacheSample, cached: bool) -> CloudLowLight {
    return cloud_valley_low_cached_light(cache, p.at, p.transmission);
}

// Only the ground path samples the high sky.
fn cloud_high_sky(p: CloudLightPoint, rise: vec3<f32>) -> f32 {
    return 0.0;
}

fn cloud_day_sky(p: CloudLightPoint, cache: CloudLightCacheSample, cached: bool,
                 shared_sun: f32) -> CloudDaylightLight {
    return cloud_daylight_cached(p.world, cache, p.at, p.transmission, shared_sun);
}
