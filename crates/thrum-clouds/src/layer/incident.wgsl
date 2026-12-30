// Ground, placed clouds and diagnostics can all take their own light
// samples. A sparse sky switches to this program on its first live choice.
fn cloud_incident(p: CloudLightPoint, cache: CloudLightCacheSample, cached: bool,
                  held_sun: ptr<function, vec2<f32>>) -> CloudIncident {
    var sun_depths = vec2(0.0);
    var diffuse = vec3(0.0, 0.0, 1.0);
    // Where daylight and low Sun blend, the daylight light
    // reuses the low-Sun path's Sun depth: one Sun-path read.
    var shared_sun = -1.0;
    if p.direct {
        if cached {
            sun_depths = cloud_valley_low_cached(p.world, p.point, cache, p.at, p.twilight, p.refine_light);
            shared_sun = sun_depths.x;
            diffuse = vec3(sun_depths, 1.0);
        } else if p.valley_plume {
            sun_depths = cloud_valley_low_sun(p.point, p.world, p.material_footprint, p.at, p.twilight, p.refine_light);
            diffuse = vec3(sun_depths, 1.0);
        } else if p.sparse && cloud.light_samples == 0u {
            let bank_sun = cloud_bank_sun(p.point, p.world, p.material_footprint, p.at);
            sun_depths = vec2(bank_sun.beam_depth, bank_sun.bank_depths.y);
            diffuse = vec3(bank_sun.bank_depths, 1.0);
        } else if p.ground_plume {
            sun_depths = cloud_plume_sun(p.point, p.world, p.material_footprint, p.at, p.twilight, p.refine_light);
            diffuse = vec3(sun_depths, 1.0);
        } else {
            // Behind mist a puff's own way to the Sun answers for two samples. Rays run in
            // groups that wait for each other, so all of them ask at the same steps.
            if !GROUND_STOPS || WEATHER_SHARED_KEYS || p.placed > 0.0 || (*held_sun).x < 0.0
                || (p.samples & 1u) == 1u {
                (*held_sun) = cloud_local_sun(p.point, p.world, p.at, p.footprint, p.sun_alignment, p.placed > 0.0);
            }
            sun_depths = (*held_sun);
            diffuse=vec3(sun_depths,1.0);
            if p.placed>0.0 && cloud.light_samples>0u {
                diffuse=cloud_placed_diffuse(p.point,p.world,p.footprint,p.sun_alignment,sun_depths,p.placed/p.upper_sigma);
            }
        }
        if GROUND_STOPS {
            sun_depths += vec2(p.fog_depth);
            diffuse = vec3(diffuse.xy + vec2(p.fog_depth), diffuse.z);
        }
    }
    var vertical = select(p.column_depths, max(p.column_depths, diffuse.xy * vec2(0.6, 0.35)), p.sparse);
    var sky_depths = vec2(0.0);
    var low_solar = p.solar;
    if p.ground_plume {
        sky_depths = cloud_plume_sky_depths(p.point, p.material_footprint, p.upper_sigma, p.twilight);
        vertical = sky_depths * vec2(2.2, 1.0);
        // Warm indirect light should not erase the difference
        // between a transmitting rim and the recessed body.
        let escape = exp(-mix(0.15, 0.35, p.twilight) * max(sky_depths.x, 0.25 * sun_depths.x));
        diffuse.z *= mix(mix(0.42, 0.19, p.twilight), 1.0, escape);
        // Warm direct scatter is strongest at thin exposed
        // walls. Do not spread it across a thick shoulder
        // merely because the far Sun cache remains open.
        let shelter = 0.16 * sky_depths.x + 0.09 * sun_depths.x;
        // Limit the unattenuated forward scatter at very
        // thin, grazing walls. Background transmission
        // still comes from the same material extinction.
        let exposed_fringe = exp(-1.6 * sun_depths.x) * p.transmission;
        low_solar *= mix(1.0, exp(-shelter) * (1.0 - 0.24 * exposed_fringe), p.twilight);
    }
    return CloudIncident(sun_depths, diffuse, low_solar, vertical, sky_depths, shared_sun);
}

fn cloud_low_sky(p: CloudLightPoint, cache: CloudLightCacheSample, cached: bool) -> CloudLowLight {
    if cached { return cloud_valley_low_cached_light(cache, p.at, p.transmission); }
    return cloud_valley_low_taps(p.point, p.material_footprint, p.at, p.transmission, p.twilight);
}

fn cloud_high_sky(p: CloudLightPoint, rise: vec3<f32>) -> f32 {
    if p.transmission <= 0.012 { return 0.0; }
    return cloud_plume_high_sky(p.point, p.material_footprint, p.upper_sigma, rise);
}

fn cloud_day_sky(p: CloudLightPoint, cache: CloudLightCacheSample, cached: bool,
                 shared_sun: f32) -> CloudDaylightLight {
    if cached { return cloud_daylight_cached(p.world, cache, p.at, p.transmission, shared_sun); }
    return cloud_daylight_taps(p.point, p.world, p.material_footprint, p.at, p.transmission);
}
