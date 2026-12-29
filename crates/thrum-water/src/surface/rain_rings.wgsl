    // Compute shore-first, shallow-first, slow-current-first freezing mask with organic jagged-crystal
    // ice shelves, and damp surface waves/rain rings smoothly to a rigid sheet where frozen.
    var water_ice_mask = 0.0;
    var water_ice_edge = 0.0;
    if environment_light.weather.weather_surface.y > 0.005 {
        let weather_ice_cover = environment_light.weather.weather_surface.y;
        let w_depth = max(0.0, row.level - row.bed);
        let w_speed = length(row.current);

        // Shallows and calm coves freeze first; deep lake center stays open in partial freeze (ice ~ 0.46)
        // and freezes solidly in deep freeze (ice ~ 0.92); fast river rapids resist longest.
        let depth_norm = clamp(w_depth / 2.4, 0.0, 1.0);
        let depth_resist = (0.72 * depth_norm + 0.28 * sqrt(depth_norm)) * 0.74;
        let flow_resist = clamp(w_speed / 1.25, 0.0, 1.0) * 0.86;
        let flow_shear = smoothstep(0.15, 0.55, flow_resist);
        // Swift narrow riverbanks scour away jagged sub-cell cyan shore-ice slivers without
        // disturbing still lake coves (`flow_shear == 0`) or solid deep freezes.
        let bank_scour = flow_shear * (1.0 - smoothstep(0.06, 0.36, w_depth)) * 0.36;
        let base_resist = depth_resist + flow_resist + bank_scour;
        let reach = weather_ice_cover * 1.02 - 0.02;
        let delta = reach - base_resist;
        let guard = 0.27 + 0.26 * flow_shear;

        // `edge_noise` is bounded within `[-guard, +guard]` and the transition/fringe band is <= 0.09.
        // Skip multi-octave edge synthesis in solid ice interior and deep open water.
        if delta > guard {
            water_ice_mask = 1.0;
        } else if delta > -guard {
            // Sample on stationary rest coordinates so Gerstner wave sway never drags the frozen shelf.
            let p_ice = input.rest;
            // Organic multi-scale crystalline edge perturbation (non-blob, jagged angular crystal shelves).
            let shelf_lobe = rain_noise(p_ice * 0.18 + vec2(4.7, 1.3));
            let edge_warp = vec2(
                rain_noise(p_ice * 0.68 + vec2(2.1, 8.3)) - 0.5,
                rain_noise(p_ice * 0.68 + vec2(9.4, 3.7)) - 0.5,
            );
            // Sharp ridge-folded crystalline edge perturbation (angular crystal facets without a
            // 3x3 Voronoi loop inlined ahead of water lighting).
            let crystal_edge = abs(
                rain_noise((p_ice + edge_warp * 0.85) * 1.15 + vec2(5.2, 1.9)) * 2.0 - 1.0,
            ) * 0.78;
            let fine_jagged = rain_noise(p_ice * 2.6 + edge_warp * 1.6);

            var edge_noise = (shelf_lobe - 0.5) * 0.16
                + (fine_jagged - 0.5) * 0.075
                + (clamp(crystal_edge, 0.0, 0.8) - 0.32) * 0.09;
            // Current-sheared organic ice breakup at river mouths so jagged translucent
            // ice tongues and broken plates form along the banks instead of a blunt cutoff.
            if flow_shear > 0.001 {
                let fdir = row.current / max(w_speed, 1e-4);
                let fperp = vec2(-fdir.y, fdir.x);
                let p_flow = vec2(dot(p_ice, fdir) * 0.34, dot(p_ice, fperp) * 1.12);
                let tongue = rain_noise(p_flow * 0.52 + edge_warp * 0.9 + vec2(3.1, 7.4)) - 0.5;
                let floe = abs(
                    rain_noise(p_flow * 1.32 + edge_warp * 1.3 + vec2(8.7, 2.5)) * 2.0 - 1.0,
                ) - 0.42;
                edge_noise += flow_shear * (tongue * 0.28 + floe * 0.18);
            }
            let resist = base_resist + edge_noise;

            // Crisp thin crystal freeze edge when freezing; softer wet slushy margin during active thaw.
            let melt_edge = smoothstep(0.05, 0.72, environment_light.weather.weather_surface.z);
            let edge_soft = mix(0.018, 0.088, melt_edge);
            water_ice_mask = smoothstep(resist - edge_soft, resist + edge_soft * 0.8, reach);
            // Tight frosted crystal lip (~15-30 cm) on freeze; slightly wider wet slushy margin on thaw.
            let rim_core = smoothstep(0.18, 0.42, water_ice_mask)
                * (1.0 - smoothstep(0.54, 0.78, water_ice_mask));
            let fringe_in = mix(0.016, 0.036, melt_edge);
            let fringe_out = mix(0.020, 0.042, melt_edge);
            let rim_fringe = smoothstep(resist - fringe_in, resist - 0.002, reach)
                * (1.0 - smoothstep(resist + 0.004, resist + fringe_out, reach));
            let bank_gate = smoothstep(0.06, 0.24, w_depth);
            water_ice_edge = max(rim_core * 0.85, rim_fringe * 0.75) * bank_gate;
        }

        // Solid ice damps surface waves cleanly to a rigid crystalline sheet.
        if water_ice_mask > 0.0 {
            let damp = 1.0 - 0.99 * water_ice_mask;
            slope *= damp;
            covariance *= damp * damp;
            // On Preset::Low, signal solid dry ice via unused fragment `row.previous_level`
            // so `water_optical_paths` skips SSR raymarching and displaced refraction lookups.
            if water.overlay.w <= 2u && water_ice_mask >= 0.99 && environment_light.weather.weather_surface.z <= 0.05 {
                row.previous_level = -1.0e30;
            }
        }
    }
    // Drops ring liquid water whatever the wind does with it, and stop where water is frozen.
    if environment_light.weather.rain_state.y > 0.005 && water_ice_mask < 0.995 {
        let rain_rung = rain_rings(input.world.xz, sqrt(length(dx) * length(dy))) * (1.0 - water_ice_mask);
        slope += rain_rung.xy;
        let rain_rough = rain_rung.z * rain_rung.z;
        covariance += vec3(rain_rough, 0.0, rain_rough);
    }
