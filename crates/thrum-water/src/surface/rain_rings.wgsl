    // Compute shore-first, shallow-first, slow-current-first freezing mask with organic jagged-crystal
    // ice shelves, and damp surface waves/rain rings smoothly to a rigid sheet where frozen.
    var water_ice_mask = 0.0;
    var water_ice_edge = 0.0;
    let weather_ice_cover = shadows.weather_surface.y;
    let weather_melt = shadows.weather_surface.z;
    if weather_ice_cover > 0.005 {
        let p_ice = input.world.xz;
        let w_depth = max(0.0, row.level - row.bed);
        let w_speed = length(row.current);

        // Organic multi-scale crystalline edge perturbation (non-blob, jagged angular crystal shelves).
        let shelf_lobe = rain_noise(p_ice * 0.18 + vec2(4.7, 1.3));
        let edge_warp = vec2(
            rain_noise(p_ice * 0.68 + vec2(2.1, 8.3)) - 0.5,
            rain_noise(p_ice * 0.68 + vec2(9.4, 3.7)) - 0.5,
        );
        let crystal_edge = weather_voronoi((p_ice + edge_warp * 0.85) * 0.92).x;
        let fine_jagged = rain_noise(p_ice * 2.6 + edge_warp * 1.6);

        // Shallows and calm coves freeze first; deep lake center stays open in partial freeze (ice ~ 0.46)
        // and freezes solidly in deep freeze (ice ~ 0.92); fast river rapids resist longest.
        let depth_norm = clamp(w_depth / 2.4, 0.0, 1.0);
        let depth_resist = (0.72 * depth_norm + 0.28 * sqrt(depth_norm)) * 0.74;
        let flow_resist = clamp(w_speed / 1.25, 0.0, 1.0) * 0.86;
        let edge_noise = (shelf_lobe - 0.5) * 0.16
            + (fine_jagged - 0.5) * 0.075
            + (clamp(crystal_edge, 0.0, 0.8) - 0.32) * 0.09;
        let resist = depth_resist + flow_resist + edge_noise;

        let reach = weather_ice_cover * 1.02 - 0.02;
        // Crisp jagged crystal freeze edge when freezing; slightly softer wet slush margin during thaw.
        let edge_soft = mix(0.024, 0.062, clamp(weather_melt, 0.0, 1.0));
        water_ice_mask = smoothstep(resist - edge_soft, resist + edge_soft * 0.8, reach);
        // Tight frosted nucleation collar right along the ice-to-open-water boundary (water_ice_mask ~ 0.15..0.55).
        let rim_core = smoothstep(0.10, 0.28, water_ice_mask)
            * (1.0 - smoothstep(0.44, 0.72, water_ice_mask));
        let rim_fringe = smoothstep(resist - 0.068, resist - 0.005, reach)
            * (1.0 - smoothstep(resist + 0.012, resist + 0.082, reach));
        water_ice_edge = max(rim_core, rim_fringe * 0.88);

        // Solid ice damps surface waves cleanly to a rigid crystalline sheet.
        let damp = 1.0 - 0.98 * water_ice_mask;
        slope *= damp;
        covariance *= damp * damp;
    }
    // Drops ring liquid water whatever the wind does with it, and stop where water is frozen.
    let rain_rung = rain_rings(input.world.xz, sqrt(length(dx) * length(dy))) * (1.0 - water_ice_mask);
    slope += rain_rung.xy;
    let rain_rough = rain_rung.z * rain_rung.z;
    covariance += vec3(rain_rough, 0.0, rain_rough);
