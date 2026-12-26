    let rain_facing = select(normalize(input.normal), -normalize(input.normal),
        scene_two_sided_material && !front_facing);
    let rained = rain_wetted(input.world_position, rain_facing, surface_base, metalness, roughness, n,
        receiver.dx, receiver.dy);
    surface_base = rained.base;
    metalness = rained.metalness;
    roughness = rained.roughness;
    n = rained.normal;
