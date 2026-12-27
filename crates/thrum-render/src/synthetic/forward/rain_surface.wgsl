    let rain_facing = select(normalize(input.normal), -normalize(input.normal),
        scene_two_sided_material && !front_facing);
    let rained = rain_wetted(input.world_position, rain_facing, surface_base, metalness, roughness, n,
        receiver.dx, receiver.dy);
    surface_base = rained.base;
    metalness = rained.metalness;
    roughness = rained.roughness;
    n = rained.normal;
    // Deep snowpack pillows over buried paver mortar, bevel, and sand-ripple AO while dry sheltered
    // surfaces (`rained.snow == 0`) keep 100% of their original crisp baked occlusion.
    surface_ao = mix(surface_ao, 1.0, smoothstep(0.20, 0.68, rained.snow));
    weather_fresnel = rained.fresnel_scale;
