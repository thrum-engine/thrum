    let cached_sun_irradiance = sun_irradiance(input.world_position);
    let transmission = material_transmission(material);
    let effective_sun = transmitted_sun(input,receiver,n,shadowed,submerged,sun_factor,transmission);
    let sun = surface_brdf(surface_base,metalness,roughness,n,
            light.direction_to_light.xyz,v,cached_sun_irradiance*effective_sun*scene_cloud(input.world_position),h,fresnel_power,transmission);
    return surface_radiance(input, surface_base, metalness, roughness, n, v, surface_ao,
        sun + evaluate_weather_light(input.world_position, rain_facing, surface_base, metalness, roughness, n, v, rained.snow, sun_factor, cached_sun_irradiance), material.emissive_cutoff.rgb*emissive.rgb, submerged, transmission);
}
