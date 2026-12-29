    let cached_sun_irradiance = sun_irradiance(input.world_position);
    let sun = direct_brdf(surface_base,metalness,roughness,n,
            light.direction_to_light.xyz,v,cached_sun_irradiance*sun_factor*scene_cloud(input.world_position),h,fresnel_power);
    return opaque_radiance(input, surface_base, metalness, roughness, n, v, surface_ao,
        sun + evaluate_weather_light(input.world_position, rain_facing, surface_base, metalness, roughness, n, v, rained.snow, sun_factor, cached_sun_irradiance), material.emissive_cutoff.rgb*emissive.rgb, submerged);
}
