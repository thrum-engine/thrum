    // Layered frozen lake & river ice shading: multi-depth parallax fractures, trapped air bubbles,
    // frosted nucleation rim, wind-drifted snow patches on ice, thawing meltwater pools, and lightning glint.
    if water_ice_mask > 0.004 || water_ice_edge > 0.004 {
        let ice_detail = shadows.weather_surface.w;
        let snow_on_ice = shadows.weather_surface.x;
        let melt_on_ice = shadows.weather_surface.z;
        let px_scale = max(length(dx), length(dy));
        let detail_fade = 1.0 - smoothstep(0.05, 0.45, px_scale);

        // Refracted view ray inside the ice slab (IOR ~ 1.31) for genuine parallax depth layers.
        let ice_ray = refract(-v, vec3(0.0, 1.0, 0.0), 1.0 / 1.31);
        let par_shift = ice_ray.xz / max(-ice_ray.y, 0.24);
        let p0 = input.world.xz;

        // Layer 0: Surface tectonic stress fractures and fine ice scratches.
        let v_top = weather_voronoi(p0 * 0.85 + vec2(rain_noise(p0 * 0.35) * 0.45));
        let top_crack = (1.0 - smoothstep(0.0, 0.032, v_top.x)) * detail_fade;
        let fine_v = weather_voronoi(p0 * 3.1 + vec2(v_top.y * 5.0));
        let fine_crack = (1.0 - smoothstep(0.0, 0.042, fine_v.x)) * detail_fade * 0.55;

        // Layer 1 (0.10 m deep): Subsurface fracture veins shifted by parallax.
        let p1 = p0 + par_shift * 0.10;
        let v_mid = weather_voronoi(p1 * 0.85 + vec2(rain_noise(p1 * 0.35) * 0.45));
        let deep_crack = (1.0 - smoothstep(0.0, 0.055, v_mid.x)) * detail_fade;

        // Layer 2 (0.24 m deep, Medium+ quality): Suspended trapped air-bubble columns & clouding.
        var bubbles = 0.0;
        if ice_detail >= 1.0 {
            let p2 = p0 + par_shift * 0.24;
            let b_cluster = rain_noise(p2 * 1.9 + vec2(3.7, 9.1));
            let b_cell = weather_voronoi(p2 * 9.5);
            let b_dot = 1.0 - smoothstep(0.0, 0.22, b_cell.x);
            bubbles = smoothstep(0.45, 0.82, b_cluster) * (0.35 + 0.65 * b_dot) * detail_fade;
        }

        // Ice thickness grows from thin transparent black ice at edge to deep blue-white slab inside.
        let thickness = clamp(water_ice_mask * (0.45 + 0.55 * shadows.weather_surface.y), 0.0, 1.0);
        let w_depth = max(0.0, row.level - row.bed);

        // Glacial blue-teal internal body scatter + refracted shallow bed visible under thin ice.
        let glacial_albedo = mix(vec3(0.09, 0.19, 0.27), vec3(0.24, 0.44, 0.56), thickness * 0.65 + bubbles * 0.35);
        let bed_visible = select(glacial_albedo * incident / 3.14159265, paths.behind * exp(-vec3(0.95, 0.48, 0.34) * max(w_depth, 0.15)), OPTICS_ENABLED);
        let clear_share = (1.0 - thickness * 0.72) * (1.0 - bubbles * 0.6) * (1.0 - melt_on_ice * 0.2);
        var ice_body = mix(glacial_albedo * incident / 3.14159265, bed_visible, clamp(clear_share, 0.08, 0.85));

        // Add glowing subsurface deep cracks, surface white stress lines, and trapped air bubbles.
        let deep_vein_col = vec3(0.42, 0.68, 0.84) * (incident / 3.14159265);
        let white_ice_col = vec3(0.78, 0.86, 0.94) * (incident / 3.14159265);
        ice_body = mix(ice_body, deep_vein_col, deep_crack * 0.58 * thickness);
        ice_body = mix(ice_body, white_ice_col, clamp(bubbles * 0.45 * thickness, 0.0, 0.55));
        ice_body = mix(ice_body, white_ice_col * 1.12, clamp((top_crack + fine_crack * 0.5) * (0.55 + 0.45 * thickness), 0.0, 0.88));

        // Surface specular reflection & crisp sunlight highlight on glossy ice.
        let ice_fresnel = 0.02 + 0.98 * pow(1.0 - max(v.y, 0.0), 5.0);
        let ice_rough = clamp(0.07 + 0.24 * top_crack + 0.18 * water_ice_edge - 0.04 * melt_on_ice, 0.04, 0.55);
        let h_ice = normalize(l + v);
        let nh_ice = max(h_ice.y, 0.0);
        let a2_ice = pow(ice_rough, 4.0);
        let d_ice = a2_ice / (3.14159265 * pow(nh_ice * nh_ice * (a2_ice - 1.0) + 1.0, 2.0));
        let ice_spec = sunlight * min(16.0, d_ice * ice_fresnel * 0.35);
        var ice_col = mix(ice_body, paths.reflected / max(fresnel, 0.04), clamp(ice_fresnel * (1.0 - 0.55 * top_crack), 0.08, 0.82)) + ice_spec;

        // Thawing meltwater pools gleaming on top of softening ice.
        if melt_on_ice > 0.02 {
            let pool_noise = rain_noise(p0 * 0.42 + vec2(11.3, 5.2));
            let melt_pool = smoothstep(0.32, 0.72, melt_on_ice * 1.25 - pool_noise * 0.65) * water_ice_mask;
            let dark_melt = mix(ice_body * 0.45, paths.reflected / max(fresnel, 0.04), clamp(ice_fresnel * 1.25, 0.15, 0.92)) + ice_spec * 1.4;
            ice_col = mix(ice_col, dark_melt, melt_pool * 0.82);
        }

        // Wind-drifted snow patches resting atop frozen lake ice (wind-scoured blue ice peeks through).
        if snow_on_ice > 0.04 && water_ice_mask > 0.35 {
            let w_vec = shadows.weather_wind.xy;
            let w_len = length(w_vec);
            let w_dir = select(vec2(1.0, 0.0), w_vec / max(w_len, 1e-4), w_len > 0.05);
            let w_perp = vec2(-w_dir.y, w_dir.x);
            let along = dot(p0, w_dir);
            let across = dot(p0, w_perp);
            let drift_n = 0.65 * rain_noise(vec2(along * 0.08, across * 0.28) + vec2(2.4, 6.1))
                + 0.35 * rain_noise(vec2(along * 0.35, across * 1.15));
            let ice_snow_thresh = mix(0.88, 0.12, snow_on_ice) + melt_on_ice * 0.35;
            let ice_snow = smoothstep(0.35, 0.75, water_ice_mask)
                * smoothstep(ice_snow_thresh - 0.14, ice_snow_thresh + 0.16, drift_n + top_crack * 0.12);
            let snow_lit = vec3(0.84, 0.88, 0.94) * (incident / 3.14159265);
            ice_col = mix(ice_col, snow_lit, ice_snow * 0.94);
        }

        // Frosted crystalline nucleation border where freezing ice meets open liquid water.
        let rim_noise = rain_noise(p0 * 4.5 + vec2(v_top.y * 3.0));
        let rim = water_ice_edge * smoothstep(0.25, 0.75, rim_noise) * (1.0 - 0.65 * melt_on_ice);
        let frost_col = vec3(0.76, 0.84, 0.92) * (incident / 3.14159265);
        light = mix(light, ice_col, water_ice_mask);
        light = mix(light, frost_col, rim * 0.65);
    }

    // Lightning flash reflection across liquid waves and frozen lake ice.
    let w_flash = shadows.weather_flash.w;
    if w_flash > 0.001 {
        let to_f = shadows.weather_flash.xyz - input.world;
        let l_f = normalize(mix(vec3(0.0, 1.0, 0.0), normalize(to_f), 0.6));
        let h_f = normalize(l_f + v);
        let nh_f = max(dot(n, h_f), 0.0);
        let f_spec = pow(nh_f, mix(48.0, 140.0, 1.0 - water_ice_mask)) * 0.9 + 0.14 * max(l_f.y, 0.0);
        let f_col = vec3(0.74, 0.86, 1.05) * (w_flash * 16000.0 / 3.14159265);
        light += f_col * (f_spec * max(fresnel, 0.18));
    }
