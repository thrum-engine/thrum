    // Layered frozen lake & river ice shading: translucent pale-glacial blue-teal body,
    // domain-warped multi-scale stress fractures, parallax subsurface fracture curtains,
    // stacked trapped air-bubble clusters, frosted nucleation rim, mirror-glossy meltwater pools,
    // matte wind-drifted snow patches, and twilight-safe directional lightning reflection.
    if water_ice_mask > 0.004 || water_ice_edge > 0.004 {
        let ice_detail = shadows.weather_surface.w;
        let snow_on_ice = shadows.weather_surface.x;
        let melt_on_ice = shadows.weather_surface.z;
        let px_scale = max(length(dx), length(dy));
        let macro_fade = 1.0 - smoothstep(0.18, 0.85, px_scale);
        let micro_fade = 1.0 - smoothstep(0.04, 0.30, px_scale);
        let inv_pi = 0.31830989;
        let env_refl = paths.reflected / max(fresnel, 0.02);

        // Refracted view ray inside the ice slab (IOR = 1.31) for genuine parallax depth layers.
        let ice_ray = refract(-v, vec3(0.0, 1.0, 0.0), 1.0 / 1.31);
        let par_shift = ice_ray.xz / max(-ice_ray.y, 0.24);
        let p0 = input.world.xz;

        // Layer 0 (y = 0): Domain-warped non-honeycomb jagged stress fractures at two scales.
        // Combining a large warped fault network with directional gating breaks up closed polygons into
        // natural branching pressure cracks that snake across clear glacial ice plates.
        let w0_a = vec2(
            rain_noise(p0 * 0.28 + vec2(1.7, 9.2)) - 0.5,
            rain_noise(p0 * 0.28 + vec2(8.3, 2.8)) - 0.5,
        );
        let w0_b = vec2(
            rain_noise(p0 * 1.35 + w0_a * 2.1 + vec2(5.1, 3.4)) - 0.5,
            rain_noise(p0 * 1.35 + w0_a * 2.1 + vec2(11.7, 6.9)) - 0.5,
        );
        let stress_p0 = vec2(p0.x * 0.72 + p0.y * 0.36, -p0.x * 0.28 + p0.y * 1.18);
        let warped0 = stress_p0 + w0_a * 1.85 + w0_b * 0.46;
        let v_macro = weather_voronoi(warped0 * 0.36);
        let crack_gate0 = smoothstep(0.18, 0.58, rain_noise(warped0 * 0.42 + vec2(3.1, 7.7)));
        let pinch = 0.55 + 0.90 * rain_noise(p0 * 1.15 + vec2(v_macro.y * 7.3, 2.1));
        let macro_aa = max(0.014, px_scale * 0.22);
        let top_crack = (1.0 - smoothstep(0.0, 0.022 * pinch + macro_aa, v_macro.x))
            * macro_fade
            * (0.28 + 0.72 * crack_gate0);
        let top_halo = (1.0 - smoothstep(0.0, 0.072 * pinch + macro_aa, v_macro.x))
            * macro_fade
            * (0.25 + 0.75 * crack_gate0);

        // Secondary surface micro-fracture splinters terminating cleanly at primary fault lines.
        let micro_p0 = vec2(p0.x * 0.58 - p0.y * 0.81, p0.x * 0.81 + p0.y * 0.58)
            + w0_a * 0.85
            + w0_b * 0.52
            + vec2(v_macro.y * 4.1, -v_macro.y * 3.3);
        let v_micro = weather_voronoi(micro_p0 * 1.25);
        let micro_aa = max(0.016, px_scale * 0.48);
        let micro_gate = smoothstep(0.32, 0.78, rain_noise(p0 * 0.78 + vec2(4.2, 7.8)));
        let micro_crack = (1.0 - smoothstep(0.0, 0.024 + micro_aa, v_micro.x))
            * micro_fade
            * micro_gate;

        // Layer 1 (depth = 0.10 m, plus mid-plane at 0.048 m on Medium+): Refracted subsurface cyan fracture veins.
        let p1 = p0 + par_shift * 0.10;
        let w1_a = vec2(
            rain_noise(p1 * 0.28 + vec2(1.7, 9.2)) - 0.5,
            rain_noise(p1 * 0.28 + vec2(8.3, 2.8)) - 0.5,
        );
        let w1_b = vec2(
            rain_noise(p1 * 1.35 + w1_a * 2.1 + vec2(5.1, 3.4)) - 0.5,
            rain_noise(p1 * 1.35 + w1_a * 2.1 + vec2(11.7, 6.9)) - 0.5,
        );
        let stress_p1 = vec2(p1.x * 0.72 + p1.y * 0.36, -p1.x * 0.28 + p1.y * 1.18);
        let warped1 = stress_p1 + w1_a * 1.85 + w1_b * 0.46;
        let v_deep = weather_voronoi(warped1 * 0.36);
        let crack_gate1 = smoothstep(0.18, 0.58, rain_noise(warped1 * 0.42 + vec2(3.1, 7.7)));
        let deep_crack = (1.0 - smoothstep(0.0, 0.048 + macro_aa * 1.2, v_deep.x))
            * macro_fade
            * (0.30 + 0.70 * crack_gate1);
        let deep_glow = (1.0 - smoothstep(0.0, 0.145 + macro_aa * 1.8, v_deep.x))
            * macro_fade
            * (0.30 + 0.70 * crack_gate1);

        var mid_crack = 0.0;
        if ice_detail >= 1.0 {
            let warped_mid = mix(warped0, warped1, 0.48);
            let v_mid = weather_voronoi(warped_mid * 0.36);
            mid_crack = (1.0 - smoothstep(0.0, 0.036 + macro_aa * 1.1, v_mid.x))
                * macro_fade
                * (0.30 + 0.70 * mix(crack_gate0, crack_gate1, 0.5));
        }

        // Layer 2 (depth = 0.22 m & 0.28 m): Suspended frozen air bubble clusters trapped beneath the top ice.
        var bubbles_upper = 0.0;
        var bubbles_lower = 0.0;
        var bubble_rim = 0.0;
        var bubble_haze = 0.0;
        if ice_detail >= 1.0 {
            let p2a = p0 + par_shift * 0.22;
            let pocket_a = smoothstep(0.36, 0.74, rain_noise(p2a * 0.78 + vec2(3.7, 9.1)));
            // Distinct pale frozen bubble discs (~3-7 cm) suspended in organic gas pockets.
            let g2a = p2a * 3.5;
            let c2a = vec2<i32>(floor(g2a));
            let f2a = fract(g2a);
            let h2a = rain_random(c2a, 61u);
            let ctr2a = 0.28 + 0.44 * h2a.xy;
            let off2a = (f2a - ctr2a) * vec2(1.0, 0.78 + 0.44 * h2a.z);
            let dist2a = length(off2a);
            let rad2a = 0.10 + 0.14 * h2a.z;
            let disc2a = (1.0 - smoothstep(rad2a * 0.35, rad2a + px_scale * 0.35, dist2a))
                * step(0.22, h2a.z);
            let ring2a = smoothstep(rad2a * 0.75, rad2a * 1.15, dist2a)
                * (1.0 - smoothstep(rad2a * 1.15, rad2a * 1.55, dist2a))
                * step(0.22, h2a.z);
            bubbles_upper = pocket_a * disc2a * micro_fade;
            bubble_rim = pocket_a * ring2a * micro_fade;

            // Secondary finer trapped bubble clusters at 0.22 m depth.
            let g2a2 = p2a * 6.8 + vec2(4.3, 7.1);
            let c2a2 = vec2<i32>(floor(g2a2));
            let f2a2 = fract(g2a2);
            let h2a2 = rain_random(c2a2, 73u);
            let ctr2a2 = 0.26 + 0.48 * h2a2.xy;
            let rad2a2 = 0.08 + 0.14 * h2a2.z;
            let disc2a2 = (1.0 - smoothstep(rad2a2 * 0.30, rad2a2 + px_scale * 0.65, length(f2a2 - ctr2a2)))
                * step(0.30, h2a2.z);
            bubbles_upper = max(bubbles_upper, pocket_a * disc2a2 * 0.88 * micro_fade);

            // Deeper trapped bubble column layer at 0.28 m parallax depth (cooler cyan tint).
            let p2b = p0 + par_shift * 0.28;
            let pocket_b = smoothstep(0.35, 0.74, rain_noise(p2b * 0.78 + vec2(3.7, 9.1)));
            let g2b = p2b * 4.1 + vec2(2.7, 5.9);
            let c2b = vec2<i32>(floor(g2b));
            let f2b = fract(g2b);
            let h2b = rain_random(c2b, 89u);
            let ctr2b = 0.28 + 0.44 * h2b.xy;
            let rad2b = 0.10 + 0.14 * h2b.z;
            let disc2b = (1.0 - smoothstep(rad2b * 0.30, rad2b + px_scale * 0.45, length(f2b - ctr2b)))
                * step(0.20, h2b.z);
            bubbles_lower = pocket_b * disc2b * micro_fade;
            bubble_haze = pocket_a * 0.36 * macro_fade;
        } else {
            let p2 = p0 + par_shift * 0.24;
            bubble_haze = smoothstep(0.42, 0.80, rain_noise(p2 * 1.1 + vec2(3.7, 9.1))) * 0.32 * macro_fade;
        }

        // Ice thickness grows from thin shore edge into a deep translucent glacial slab.
        let thickness = clamp(water_ice_mask * (0.48 + 0.52 * weather_ice_cover), 0.0, 1.0);
        let w_depth = max(0.0, row.level - row.bed);
        let melt_drive = smoothstep(0.05, 0.72, melt_on_ice);

        // Distinct translucent pale-glacial blue-teal body clearly contrasting with dark lake water,
        // keeping enough depth saturation in direct sun so white fractures, bubbles, and snow pop.
        let plate_tone = clamp(
            0.35 * thickness
                + 0.20 * (v_macro.y - 0.5)
                + 0.40 * bubble_haze
                + 0.16 * rain_noise(p0 * 0.28 + vec2(6.3, 1.9)),
            0.0,
            1.0,
        );
        let glacial_albedo = mix(vec3(0.38, 0.58, 0.72), vec3(0.62, 0.80, 0.90), plate_tone);
        var ice_body = glacial_albedo * (incident * inv_pi);
        if OPTICS_ENABLED {
            // Subtle shallow bed visibility right near very thin shore shelves without darkening deep ice.
            let shallow_clear = (1.0 - smoothstep(0.05, 0.70, w_depth)) * (1.0 - thickness * 0.65) * 0.28;
            let bed_tinted = paths.behind * exp(-vec3(0.85, 0.38, 0.24) * max(w_depth, 0.10))
                + glacial_albedo * (incident * inv_pi) * 0.28;
            ice_body = mix(ice_body, bed_tinted, shallow_clear);
        }
        // Subtle cool-cyan internal glacial subsurface scatter under direct sunlight.
        ice_body += sunlight * vec3(0.18, 0.48, 0.70) * (0.032 * (1.0 - 0.45 * melt_drive) * (0.4 + 0.6 * thickness));

        // Composite interior parallax features from deepest layer upward to surface micro-fractures.
        let lower_bubble_col = vec3(0.66, 0.86, 0.96) * (incident * inv_pi);
        let upper_bubble_col = vec3(0.94, 0.98, 1.00) * (incident * inv_pi) * 1.15;
        let deep_shadow_col = vec3(0.09, 0.29, 0.46) * (incident * inv_pi);
        let deep_vein_col = vec3(0.16, 0.54, 0.76) * (incident * inv_pi);
        let mid_vein_col = vec3(0.28, 0.68, 0.88) * (incident * inv_pi);
        let surface_crack_col = vec3(0.94, 0.98, 1.00) * (incident * inv_pi);

        ice_body = mix(ice_body, deep_shadow_col, clamp(bubble_rim * 0.30 * thickness, 0.0, 0.30));
        ice_body = mix(ice_body, lower_bubble_col, clamp(bubbles_lower * 0.72 * thickness, 0.0, 0.72));
        ice_body = mix(ice_body, upper_bubble_col, clamp(bubbles_upper * 0.88 * thickness, 0.0, 0.88));
        ice_body = mix(ice_body, deep_shadow_col, clamp(deep_glow * 0.52 * thickness, 0.0, 0.56));
        ice_body = mix(ice_body, deep_vein_col, clamp(deep_crack * 0.74 * thickness, 0.0, 0.76));
        ice_body = mix(ice_body, mid_vein_col, clamp(mid_crack * 0.64 * thickness, 0.0, 0.68));

        // Thawing softens surface crack contrast as meltwater fills crystal fissures.
        let crack_sharp = 1.0 - 0.55 * melt_drive;
        let crack_surface = clamp((top_crack + micro_crack * 0.72) * crack_sharp, 0.0, 1.0);
        ice_body = mix(ice_body, surface_crack_col, clamp(top_halo * 0.20 * crack_sharp, 0.0, 0.25));
        ice_body = mix(
            ice_body,
            surface_crack_col * 1.18,
            clamp(crack_surface * (0.68 + 0.32 * thickness), 0.0, 0.94),
        );

        // Subtle crystal facet normal undulation for lifelike glossy highlights on bare ice.
        let ice_micro_n = vec2(
            rain_noise(p0 * 4.2 + vec2(1.1, 6.4)) - 0.5,
            rain_noise(p0 * 4.2 + vec2(7.9, 2.3)) - 0.5,
        ) * (0.045 * micro_fade * (1.0 - 0.7 * melt_drive));
        let n_ice = normalize(vec3(ice_micro_n.x, 1.0, ice_micro_n.y));
        let ice_fresnel = 0.018 + 0.982 * pow(1.0 - max(dot(n_ice, v), 0.0), 5.0);
        let ice_rough = clamp(0.14 + 0.28 * crack_surface + 0.20 * water_ice_edge, 0.12, 0.58);
        let h_ice = normalize(l + v);
        let nh_ice = max(dot(n_ice, h_ice), 0.0);
        let a2_ice = pow(ice_rough, 4.0);
        let d_ice = a2_ice * inv_pi / pow(nh_ice * nh_ice * (a2_ice - 1.0) + 1.0, 2.0);
        let ice_spec = sunlight * min(14.0, d_ice * ice_fresnel * 0.32);

        // Moderate sky reflection on bare ice keeps glacial body, fractures, and bubbles vivid.
        let refl_share = clamp(ice_fresnel * 0.54 * (1.0 - 0.68 * crack_surface), 0.05, 0.48);
        var ice_col = mix(ice_body, env_refl, refl_share) + ice_spec;

        // Active thaw (melt > 0.05): dark, mirror-glossy surface meltwater pools collecting on softening ice.
        var melt_pool = 0.0;
        if melt_on_ice > 0.05 {
            let pool_n1 = rain_noise(p0 * 0.26 + vec2(11.3, 5.2));
            let pool_n2 = rain_noise(p0 * 0.88 + vec2(pool_n1 * 1.4, -pool_n1 * 0.9) + vec2(3.1, 14.7));
            let pool_field = 0.68 * pool_n1 + 0.32 * pool_n2;
            let pool_thresh = mix(0.76, 0.28, melt_drive);
            melt_pool = smoothstep(pool_thresh - 0.10, pool_thresh + 0.10, pool_field) * water_ice_mask;

            // Mirror-glossy pool surface (roughness ~ 0.04), darker wet-ice floor, strong sky reflection.
            let melt_rough = 0.04;
            let a2_melt = pow(melt_rough, 4.0);
            let nh_melt = max(h_ice.y, 0.0);
            let d_melt = a2_melt * inv_pi / pow(nh_melt * nh_melt * (a2_melt - 1.0) + 1.0, 2.0);
            let melt_fresnel = clamp(0.20 + 0.80 * pow(1.0 - max(v.y, 0.0), 4.0), 0.20, 0.94);
            let melt_spec = sunlight * min(18.0, d_melt * melt_fresnel * 0.38);
            let wet_ice_base = ice_body * vec3(0.30, 0.40, 0.50);
            let dark_melt = mix(wet_ice_base, env_refl, melt_fresnel) + melt_spec;
            // Dampen surrounding exposed thawing ice slightly so the transition into pools reads naturally.
            ice_col = mix(ice_col, ice_col * vec3(0.76, 0.82, 0.88), melt_drive * 0.28);
            ice_col = mix(ice_col, dark_melt, melt_pool * 0.88);
        }

        // Wind-drifted matte snow patches settling atop thick ice when snow > 0.15 (masking out ice specular).
        if snow_on_ice > 0.15 && water_ice_mask > 0.35 {
            let w_vec = shadows.weather_wind.xy;
            let w_len = length(w_vec);
            let w_dir = select(vec2(1.0, 0.0), w_vec / max(w_len, 1e-4), w_len > 0.05);
            let w_perp = vec2(-w_dir.y, w_dir.x);
            let along = dot(p0, w_dir);
            let across = dot(p0, w_perp);
            let eddy = rain_noise(p0 * 0.22 + vec2(9.1, 3.4)) - 0.5;
            let drift_macro = rain_noise(vec2(along * 0.09, across * 0.28) + vec2(2.4 + eddy * 0.8, 6.1));
            let drift_ridge = rain_noise(vec2(along * 0.36, across * 1.18) + vec2(7.3, 1.8 + drift_macro * 1.1));
            let drift_n = 0.60 * drift_macro + 0.40 * drift_ridge;
            let snow_drive = smoothstep(0.15, 0.92, snow_on_ice) * (1.0 - 0.65 * melt_drive);
            let ice_snow_thresh = mix(0.86, 0.28, snow_drive);
            let ice_snow = smoothstep(0.42, 0.82, water_ice_mask)
                * smoothstep(ice_snow_thresh - 0.11, ice_snow_thresh + 0.13, drift_n + top_crack * 0.10)
                * (1.0 - melt_pool * 0.95);
            if ice_snow > 0.004 {
                // Matte bright white snow (roughness ~ 0.78) with sculpted wind-sastrugi shade, masking out ice specular.
                let ridge_shade = 0.94 + 0.10 * rain_noise(vec2((along + 0.35) * 0.36, across * 1.18) + vec2(7.3, 1.8));
                let snow_rough = 0.78;
                let a2_snow = pow(snow_rough, 4.0);
                let nh_snow = max(h_ice.y, 0.0);
                let d_snow = a2_snow * inv_pi / pow(nh_snow * nh_snow * (a2_snow - 1.0) + 1.0, 2.0);
                let snow_spec = sunlight * (d_snow * 0.04 * max(l.y, 0.0));
                let snow_lit = vec3(0.85, 0.89, 0.94) * (incident * inv_pi * ridge_shade) + snow_spec;
                ice_col = mix(ice_col, snow_lit, ice_snow * 0.96);
            }
        }

        // Crisp frosted white nucleation rim along the ice-to-open-water boundary; melts into wet slushy margin on thaw.
        let rim_crystal = rain_noise(p0 * 4.8 + vec2(v_macro.y * 3.1, -v_macro.y * 2.3));
        let frost_rim = water_ice_edge * smoothstep(0.14, 0.70, rim_crystal) * (1.0 - smoothstep(0.05, 0.55, melt_on_ice));
        let frost_col = vec3(0.90, 0.95, 0.99) * (incident * inv_pi) * 1.08;
        let slush_rim = water_ice_edge * smoothstep(0.05, 0.55, melt_on_ice) * (0.45 + 0.55 * rim_crystal);
        let slush_col = mix(
            vec3(0.24, 0.34, 0.42) * (incident * inv_pi),
            env_refl,
            clamp(ice_fresnel * 0.85, 0.14, 0.65),
        );

        light = mix(light, ice_col, water_ice_mask);
        light = mix(light, frost_col, frost_rim * 0.88);
        light = mix(light, slush_col, slush_rim * 0.65);
    }

    // Twilight-safe directional lightning flash reflection across dark storm waves and frozen lake ice.
    let w_flash = shadows.weather_flash.w;
    if w_flash > 0.001 {
        let to_bolt_xz = shadows.weather_flash.xz - input.world.xz;
        let bolt_hdist = max(length(to_bolt_xz), 1.0);
        let bolt_dir_xz = to_bolt_xz / bolt_hdist;
        let bolt_elev = clamp(shadows.weather_flash.y * 0.32 / bolt_hdist, 0.16, 0.58);
        let l_f = normalize(vec3(bolt_dir_xz.x, bolt_elev, bolt_dir_xz.y));
        let h_f = normalize(l_f + v);
        let nh_f = max(dot(n, h_f), 0.0);

        // Vertical lightning-channel reflection path aligned strongly toward the strike azimuth.
        let r_f = reflect(-v, n);
        let r_horiz = max(length(r_f.xz), 1e-4);
        let az_align = max(dot(r_f.xz / r_horiz, bolt_dir_xz), 0.0);
        let bolt_top = clamp(shadows.weather_flash.y / bolt_hdist, 0.28, 0.95);
        let in_col = smoothstep(0.0, 0.07, r_f.y) * (1.0 - smoothstep(bolt_top, bolt_top + 0.28, r_f.y));

        let liquid = 1.0 - water_ice_mask;
        let col_core = pow(az_align, mix(22.0, 68.0, liquid)) * in_col;
        let col_halo = pow(az_align, mix(6.0, 14.0, liquid)) * in_col * 0.24;
        let glint_peak = pow(nh_f, mix(42.0, 150.0, liquid)) * 0.62;
        let atten = 1.0 / (1.0 + bolt_hdist * bolt_hdist / 18000.0);
        // Restrained sky-bounce floor keeps dark storm waves moody without washing out the lake.
        let f_spec = min((col_core * 0.95 + col_halo + glint_peak) * atten, 1.35) + 0.016 * atten;
        let f_col = vec3(0.68, 0.84, 1.08) * (w_flash * 2300.0 / 3.14159265);
        light += f_col * (f_spec * max(fresnel, 0.10));
    }
