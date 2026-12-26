    // Compute shore-first, shallow-first, slow-current-first freezing mask and damp waves/rings on ice.
    var water_ice_mask = 0.0;
    var water_ice_edge = 0.0;
    let weather_ice_cover = shadows.weather_surface.y;
    if weather_ice_cover > 0.005 {
        let w_depth = max(0.0, row.level - row.bed);
        let w_speed = length(row.current);
        let plate_noise = rain_noise(input.world.xz * 0.22 + vec2(4.7, 1.3));
        let edge_detail = rain_noise(input.world.xz * 1.45 - vec2(2.1, 8.3));
        // Shallows and calm coves freeze first; deep lake center freezes second; fast river currents resist longest.
        let resist = clamp(w_depth / 2.5, 0.0, 1.0) * 0.52
            + clamp(w_speed / 1.4, 0.0, 1.0) * 0.44
            + (plate_noise * 0.65 + edge_detail * 0.35 - 0.5) * 0.20;
        let reach = weather_ice_cover * 1.08 - 0.04;
        water_ice_mask = smoothstep(resist - 0.09, resist + 0.06, reach);
        water_ice_edge = smoothstep(resist - 0.14, resist - 0.01, reach) * (1.0 - smoothstep(resist + 0.02, resist + 0.18, reach));
        // Solid ice damps surface waves cleanly to a rigid sheet.
        let damp = 1.0 - 0.96 * water_ice_mask;
        slope *= damp;
        covariance *= damp * damp;
    }
    // Drops ring liquid water whatever the wind does with it, and stop where water is frozen.
    let rain_rung = rain_rings(input.world.xz, sqrt(length(dx) * length(dy))) * (1.0 - water_ice_mask);
    slope += rain_rung.xy;
    let rain_rough = rain_rung.z * rain_rung.z;
    covariance += vec3(rain_rough, 0.0, rain_rough);
