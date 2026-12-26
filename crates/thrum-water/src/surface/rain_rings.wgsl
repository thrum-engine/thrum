    // Drops ring the water whatever the wind does with it.
    let rain_rung = rain_rings(input.world.xz, sqrt(length(dx) * length(dy)));
    slope += rain_rung.xy;
    let rain_rough = rain_rung.z * rain_rung.z;
    covariance += vec3(rain_rough, 0.0, rain_rough);
