    // Layered frozen lake & river ice shading: translucent pale-glacial blue-teal body,
    // domain-warped multi-scale stress fractures, parallax subsurface fracture curtains,
    // stacked trapped air-bubble clusters, frosted nucleation rim, dark mirror-glossy meltwater pools,
    // matte wind-drifted snow patches, and twilight-safe directional lightning reflection.
    if water_ice_mask > 0.004 || water_ice_edge > 0.004 {
        let ice_detail = shadows.weather_surface.w;
        let snow_on_ice = shadows.weather_surface.x;
        let melt_on_ice = shadows.weather_surface.z;
        let melt_drive = smoothstep(0.05, 0.72, melt_on_ice);
        let px_scale = max(length(dx), length(dy));
        let macro_fade = 1.0 - smoothstep(0.18, 0.85, px_scale);
        let micro_fade = 1.0 - smoothstep(0.04, 0.30, px_scale);
        let inv_pi = 0.31830989;
        let p0 = input.world.xz;
        let h_ice = normalize(l + v);
        let incident_pi = incident * inv_pi;

        // Compute wind-drifted snow coverage early so thick snowdrifts covering frozen lake ice
        // (with no active thaw) skip all subsurface Voronoi fracture and bubble layers cleanly,
        // and keep snow temporaries tightly scoped to minimize fragment register pressure.
        let snow_drive = smoothstep(0.15, 0.92, snow_on_ice) * (1.0 - 0.88 * melt_drive);
        var ice_snow_thresh = 1.0;
        var drift_n = 0.0;
        var ice_snow_base = 0.0;
        var snow_ridge_shade = 0.98;
        if snow_drive > 0.02 && water_ice_mask > 0.35 {
            let w_vec = shadows.weather_wind.xy;
            let w_len = length(w_vec);
            let w_dir = select(vec2(1.0, 0.0), w_vec / max(w_len, 1e-4), w_len > 0.05);
            let w_perp = vec2(-w_dir.y, w_dir.x);
            let snow_along = dot(p0, w_dir);
            let snow_across = dot(p0, w_perp);
            var eddy = 0.0;
            if ice_detail >= 0.5 {
                eddy = rain_noise(p0 * 0.22 + vec2(9.1, 3.4)) - 0.5;
            }
            let drift_macro = rain_noise(vec2(snow_along * 0.09, snow_across * 0.28) + vec2(2.4 + eddy * 0.8, 6.1));
            ice_snow_thresh = mix(0.86, 0.28, snow_drive);
            // Only evaluate fine drift ridges if macro drift can reach the snow threshold.
            if 0.60 * drift_macro + 0.48 > ice_snow_thresh - 0.11 {
                let drift_ridge = rain_noise(vec2(snow_along * 0.36, snow_across * 1.18) + vec2(7.3, 1.8 + drift_macro * 1.1));
                drift_n = 0.60 * drift_macro + 0.40 * drift_ridge;
                ice_snow_base = smoothstep(0.42, 0.82, water_ice_mask)
                    * smoothstep(ice_snow_thresh - 0.11, ice_snow_thresh + 0.13, drift_n);
                if ice_snow_base > 0.004 && ice_detail >= 0.5 && macro_fade > 0.005 {
                    snow_ridge_shade = 0.94 + 0.10 * rain_noise(vec2((snow_along + 0.35) * 0.36, snow_across * 1.18) + vec2(7.3, 1.8));
                }
            }
        }

        // Seamless fast path when matte wind-drifted snow fully covers the frozen surface.
        let snow_buried = ice_snow_base >= 0.962 && melt_on_ice <= 0.05 && water_ice_edge < 0.004;
        var ice_col = vec3(0.0);
        var macro_cell_id = 0.5;
        var env_refl = vec3(0.0);
        var flat_fresnel = 0.02;

        if snow_buried {
            let snow_rough = 0.78;
            let a2_snow = pow(snow_rough, 4.0);
            let nh_snow = max(h_ice.y, 0.0);
            let d_snow = a2_snow * inv_pi / pow(nh_snow * nh_snow * (a2_snow - 1.0) + 1.0, 2.0);
            let snow_spec = sunlight * (d_snow * 0.04 * max(l.y, 0.0));
            ice_col = vec3(0.85, 0.89, 0.94) * (incident_pi * snow_ridge_shade) + snow_spec;
        } else {
            env_refl = paths.reflected / max(fresnel, 0.02);
            flat_fresnel = water_fresnel(max(v.y, 0.0));

            // Refracted view ray inside the ice slab (IOR = 1.31) for genuine parallax depth layers.
            let ice_ray = refract(-v, vec3(0.0, 1.0, 0.0), 1.0 / 1.31);
            let par_shift = ice_ray.xz / max(-ice_ray.y, 0.24);
            let macro_aa = max(0.014, px_scale * 0.22);

            // Layer 0 (y = 0) & Layer 1 (0.10 m / 0.048 m): Domain-warped stress fractures and
            // parallax subsurface cyan fracture curtains, distance-culled and tiered by ice_detail.
            var macro_tone_n = 0.5;
            var top_crack = 0.0;
            var top_halo = 0.0;
            var micro_crack = 0.0;
            var deep_crack = 0.0;
            var deep_glow = 0.0;
            var mid_crack = 0.0;

            if macro_fade > 0.005 {
                let w0_a = vec2(
                    rain_noise(p0 * 0.28 + vec2(1.7, 9.2)) - 0.5,
                    rain_noise(p0 * 0.28 + vec2(8.3, 2.8)) - 0.5,
                );
                macro_tone_n = w0_a.y + 0.5;
                var w0_b = vec2(0.0);
                if ice_detail >= 0.5 {
                    w0_b = vec2(
                        rain_noise(p0 * 1.35 + w0_a * 2.1 + vec2(5.1, 3.4)) - 0.5,
                        rain_noise(p0 * 1.35 + w0_a * 2.1 + vec2(11.7, 6.9)) - 0.5,
                    );
                }
                let stress_p0 = vec2(p0.x * 0.72 + p0.y * 0.36, -p0.x * 0.28 + p0.y * 1.18);
                let warped0 = stress_p0 + w0_a * 1.85 + w0_b * 0.46;
                let v_macro = weather_voronoi(warped0 * 0.36);
                macro_cell_id = mix(0.5, v_macro.y, macro_fade);
                var crack_gate0 = smoothstep(-0.32, 0.08, w0_a.x);
                var pinch = 0.65 + 0.70 * v_macro.y;
                if ice_detail >= 0.5 {
                    crack_gate0 = smoothstep(0.18, 0.58, rain_noise(warped0 * 0.42 + vec2(3.1, 7.7)));
                    pinch = 0.55 + 0.90 * rain_noise(p0 * 1.15 + vec2(v_macro.y * 7.3, 2.1));
                }
                top_crack = (1.0 - smoothstep(0.0, 0.022 * pinch + macro_aa, v_macro.x))
                    * macro_fade
                    * (0.28 + 0.72 * crack_gate0);
                top_halo = (1.0 - smoothstep(0.0, 0.072 * pinch + macro_aa, v_macro.x))
                    * macro_fade
                    * (0.25 + 0.75 * crack_gate0);

                // Secondary surface micro-fracture splinters terminating cleanly at primary fault lines
                // (High/Ultra close-up only).
                if ice_detail >= 1.5 && micro_fade > 0.005 {
                    let micro_p0 = vec2(p0.x * 0.58 - p0.y * 0.81, p0.x * 0.81 + p0.y * 0.58)
                        + w0_a * 0.85
                        + w0_b * 0.52
                        + vec2(v_macro.y * 4.1, -v_macro.y * 3.3);
                    let v_micro = weather_voronoi(micro_p0 * 1.25);
                    let micro_aa = max(0.016, px_scale * 0.48);
                    let micro_gate = smoothstep(0.32, 0.78, rain_noise(p0 * 0.78 + vec2(4.2, 7.8)));
                    micro_crack = (1.0 - smoothstep(0.0, 0.024 + micro_aa, v_micro.x))
                        * micro_fade
                        * micro_gate;
                }

                // Layer 1 (depth = 0.10 m on Medium+, plus mid-plane at 0.048 m on Ultra close-up):
                // Refracted subsurface cyan fracture curtains reusing the surface warp vector.
                if ice_detail >= 0.5 {
                    let p1 = p0 + par_shift * 0.10;
                    let stress_p1 = vec2(p1.x * 0.72 + p1.y * 0.36, -p1.x * 0.28 + p1.y * 1.18);
                    let warped1 = stress_p1 + w0_a * 1.85 + w0_b * 0.46;
                    let v_deep = weather_voronoi(warped1 * 0.36);
                    deep_crack = (1.0 - smoothstep(0.0, 0.048 + macro_aa * 1.2, v_deep.x))
                        * macro_fade
                        * (0.30 + 0.70 * crack_gate0);
                    deep_glow = (1.0 - smoothstep(0.0, 0.145 + macro_aa * 1.8, v_deep.x))
                        * macro_fade
                        * (0.30 + 0.70 * crack_gate0);

                    if ice_detail >= 2.5 && micro_fade > 0.005 {
                        let warped_mid = mix(warped0, warped1, 0.48);
                        let v_mid = weather_voronoi(warped_mid * 0.36);
                        mid_crack = (1.0 - smoothstep(0.0, 0.036 + macro_aa * 1.1, v_mid.x))
                            * micro_fade
                            * (0.30 + 0.70 * crack_gate0);
                    }
                }
            }

            // Layer 2 (depth = 0.22 m & 0.28 m): Suspended frozen air bubble clusters trapped beneath top ice.
            // Low: cheap 1-tap bubble haze; Medium: single upper layer close-up; High/Ultra: dual-depth close-up.
            var bubbles_upper = 0.0;
            var bubbles_lower = 0.0;
            var bubble_rim = 0.0;
            var bubble_haze = 0.0;
            if macro_fade > 0.005 {
                let p2a = p0 + par_shift * 0.22;
                let pocket_a = smoothstep(0.36, 0.74, rain_noise(p2a * 0.78 + vec2(3.7, 9.1)));
                bubble_haze = pocket_a * 0.36 * macro_fade;
                if ice_detail >= 0.5 && micro_fade > 0.01 {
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

                    // High/Ultra: finer secondary cluster at 0.22 m plus deeper 0.28 m parallax column.
                    if ice_detail >= 1.5 {
                        let g2a2 = p2a * 6.8 + vec2(4.3, 7.1);
                        let c2a2 = vec2<i32>(floor(g2a2));
                        let f2a2 = fract(g2a2);
                        let h2a2 = rain_random(c2a2, 73u);
                        let ctr2a2 = 0.26 + 0.48 * h2a2.xy;
                        let rad2a2 = 0.08 + 0.14 * h2a2.z;
                        let disc2a2 = (1.0 - smoothstep(rad2a2 * 0.30, rad2a2 + px_scale * 0.65, length(f2a2 - ctr2a2)))
                            * step(0.30, h2a2.z);
                        bubbles_upper = max(bubbles_upper, pocket_a * disc2a2 * 0.88 * micro_fade);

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
                    }
                }
            }

            // Ice thickness grows from thin shore edge into a deep translucent glacial slab.
            let thickness = clamp(water_ice_mask * (0.48 + 0.52 * weather_ice_cover), 0.0, 1.0);
            let w_depth = max(0.0, row.level - row.bed);

            // Distinct translucent pale-glacial blue-teal body clearly contrasting with dark lake water,
            // keeping enough depth saturation in direct sun so white fractures, bubbles, and snow pop.
            let plate_tone = clamp(
                0.35 * thickness
                    + 0.20 * (macro_cell_id - 0.5)
                    + 0.40 * bubble_haze
                    + 0.16 * macro_tone_n,
                0.0,
                1.0,
            );
            let glacial_albedo = mix(vec3(0.38, 0.58, 0.72), vec3(0.62, 0.80, 0.90), plate_tone);
            var ice_body = glacial_albedo * incident_pi;
            if OPTICS_ENABLED && w_depth < 0.70 {
                // Subtle shallow bed visibility right near very thin shore shelves without darkening deep ice.
                let shallow_clear = (1.0 - smoothstep(0.05, 0.70, w_depth)) * (1.0 - thickness * 0.65) * 0.28;
                let bed_tinted = paths.behind * exp(-vec3(0.85, 0.38, 0.24) * max(w_depth, 0.10))
                    + glacial_albedo * incident_pi * 0.28;
                ice_body = mix(ice_body, bed_tinted, shallow_clear);
            }
            // Subtle cool-cyan internal glacial subsurface scatter under direct sunlight.
            ice_body += sunlight * vec3(0.18, 0.48, 0.70) * (0.032 * (1.0 - 0.55 * melt_drive) * (0.4 + 0.6 * thickness));

            // Composite interior parallax features from deepest layer upward to surface micro-fractures.
            let lower_bubble_col = vec3(0.66, 0.86, 0.96) * incident_pi;
            let upper_bubble_col = vec3(0.94, 0.98, 1.00) * incident_pi * 1.15;
            let deep_shadow_col = vec3(0.09, 0.29, 0.46) * incident_pi;
            let deep_vein_col = vec3(0.16, 0.54, 0.76) * incident_pi;
            let mid_vein_col = vec3(0.28, 0.68, 0.88) * incident_pi;
            let surface_crack_col = vec3(0.94, 0.98, 1.00) * incident_pi;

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
            var n_ice = vec3(0.0, 1.0, 0.0);
            if ice_detail >= 0.5 && micro_fade > 0.005 {
                let ice_micro_n = vec2(
                    rain_noise(p0 * 4.2 + vec2(1.1, 6.4)) - 0.5,
                    rain_noise(p0 * 4.2 + vec2(7.9, 2.3)) - 0.5,
                ) * (0.045 * micro_fade * (1.0 - 0.7 * melt_drive));
                n_ice = normalize(vec3(ice_micro_n.x, 1.0, ice_micro_n.y));
            }
            let ice_fresnel = 0.018 + 0.982 * pow(1.0 - max(dot(n_ice, v), 0.0), 5.0);
            let ice_rough = clamp(0.14 + 0.28 * crack_surface + 0.20 * water_ice_edge, 0.12, 0.58);
            let nh_ice = max(dot(n_ice, h_ice), 0.0);
            let a2_ice = pow(ice_rough, 4.0);
            let d_ice = a2_ice * inv_pi / pow(nh_ice * nh_ice * (a2_ice - 1.0) + 1.0, 2.0);
            let ice_spec = sunlight * min(14.0, d_ice * ice_fresnel * 0.32);

            // Moderate sky reflection on bare ice keeps glacial body, fractures, and bubbles vivid;
            // exposed thawing ice turns slightly more granular/matte so standing liquid melt pools read mirror-glossy.
            let refl_share = clamp(
                ice_fresnel * 0.54 * (1.0 - 0.68 * crack_surface) * (1.0 - 0.48 * melt_drive),
                0.04,
                0.48,
            );
            ice_col = mix(ice_body, env_refl, refl_share) + ice_spec;

            // Active thaw (melt > 0.05): dark, wet, mirror-glossy meltwater pools collecting in
            // irregular domain-warped depressions atop darker waterlogged thawing lake ice.
            var melt_pool = 0.0;
            if melt_on_ice > 0.05 {
                let melt_onset = smoothstep(0.05, 0.28, melt_on_ice);
                // Multi-octave domain-warped irregular meltwater basins & drainage channels
                // (cohesive organic puddles with crisp liquid shorelines, never circular blobs).
                let mp_warp = vec2(
                    rain_noise(p0 * 0.24 + vec2(11.3, 5.2)) - 0.5,
                    rain_noise(p0 * 0.24 + vec2(4.7, 17.9)) - 0.5,
                );
                let mp_p = vec2(p0.x * 0.85 + p0.y * 0.35, -p0.x * 0.25 + p0.y * 1.15) + mp_warp * 2.3;
                let pool_n1 = rain_noise(mp_p * 0.19 + vec2(6.1, 13.4));
                let pool_n2 = rain_noise(mp_p * 0.58 + vec2(-mp_warp.y * 1.5, mp_warp.x * 1.5) + vec2(3.1, 14.7));
                var pool_field = 0.68 * pool_n1 + 0.32 * pool_n2;
                if ice_detail >= 0.5 && macro_fade > 0.005 {
                    let pool_n3 = rain_noise(mp_p * 1.45 + vec2(9.2, 2.6));
                    pool_field = 0.58 * pool_n1 + 0.28 * pool_n2 + 0.14 * pool_n3;
                }
                pool_field += top_halo * 0.045;
                let pool_thresh = mix(0.75, 0.515, melt_drive);
                melt_pool = smoothstep(pool_thresh - 0.032, pool_thresh + 0.028, pool_field)
                    * melt_onset
                    * water_ice_mask;
                // Capillary-soaked dark damp ice rim framing each meltwater pool.
                let wet_collar = smoothstep(pool_thresh - 0.095, pool_thresh + 0.010, pool_field)
                    * melt_onset
                    * water_ice_mask;

                // Saturated dark slate-teal submerged wet-ice floor (~55% darker than bare ice)
                // with softened underwater cracks (surface fissures index-matched by liquid water).
                let wet_albedo = mix(vec3(0.09, 0.17, 0.24), vec3(0.15, 0.24, 0.32), plate_tone);
                var wet_ice_floor = wet_albedo * incident_pi;
                wet_ice_floor = mix(wet_ice_floor, deep_shadow_col * 0.50, clamp(deep_glow * 0.34 * thickness, 0.0, 0.34));
                wet_ice_floor = mix(wet_ice_floor, deep_vein_col * 0.42, clamp(deep_crack * 0.30 * thickness, 0.0, 0.30));
                wet_ice_floor = mix(
                    wet_ice_floor,
                    vec3(0.24, 0.36, 0.44) * incident_pi,
                    clamp(top_crack * 0.14, 0.0, 0.14),
                );

                // Glass-flat mirror-glossy meltwater surface (roughness = 0.035) using physical water
                // Fresnel so puddles reflect trees and sky crisply without washing out to bright cyan.
                let melt_rough = 0.035;
                let a2_melt = pow(melt_rough, 4.0);
                let nh_melt = max(h_ice.y, 0.0);
                let d_melt = a2_melt * inv_pi / pow(nh_melt * nh_melt * (a2_melt - 1.0) + 1.0, 2.0);
                let pool_fresnel = clamp(
                    flat_fresnel * mix(0.90, 1.06, paths.mirror_coverage),
                    0.035,
                    0.72,
                );
                let melt_spec = sunlight * min(24.0, d_melt * max(pool_fresnel, 0.04) * 0.48);
                let dark_melt = mix(wet_ice_floor, env_refl, pool_fresnel) + melt_spec;

                // Soften surrounding exposed thawing ice slightly and darken the wet collar around pools.
                ice_col = mix(ice_col, ice_col * vec3(0.78, 0.84, 0.89), melt_drive * 0.38);
                ice_col = mix(ice_col, ice_col * vec3(0.56, 0.65, 0.72), wet_collar * (1.0 - melt_pool) * 0.72);
                ice_col = mix(ice_col, dark_melt, melt_pool * 0.96);
            }

            // Wind-drifted matte snow patches settling atop thick ice when snow > 0.15 (masking out ice specular).
            if snow_drive > 0.02 && water_ice_mask > 0.35 && drift_n + top_crack * 0.10 > ice_snow_thresh - 0.11 {
                let ice_snow = smoothstep(0.42, 0.82, water_ice_mask)
                    * smoothstep(ice_snow_thresh - 0.11, ice_snow_thresh + 0.13, drift_n + top_crack * 0.10)
                    * (1.0 - melt_pool * 0.98);
                if ice_snow > 0.004 {
                    let snow_rough = 0.78;
                    let a2_snow = pow(snow_rough, 4.0);
                    let nh_snow = max(h_ice.y, 0.0);
                    let d_snow = a2_snow * inv_pi / pow(nh_snow * nh_snow * (a2_snow - 1.0) + 1.0, 2.0);
                    let snow_spec = sunlight * (d_snow * 0.04 * max(l.y, 0.0));
                    let snow_albedo = mix(vec3(0.85, 0.89, 0.94), vec3(0.56, 0.62, 0.68), melt_drive);
                    let snow_lit = snow_albedo * (incident_pi * snow_ridge_shade) + snow_spec;
                    let snow_blend = clamp(ice_snow * 1.04, 0.0, 1.0);
                    ice_col = mix(ice_col, snow_lit, snow_blend);
                }
            }
        }

        light = mix(light, ice_col, water_ice_mask);

        // Crisp frosted white nucleation rim along the ice-to-open-water boundary; melts into a dark wet slushy margin.
        if water_ice_edge > 0.004 {
            let rim_crystal = rain_noise(p0 * 4.8 + vec2(macro_cell_id * 3.1, -macro_cell_id * 2.3));
            let melt_rim = smoothstep(0.05, 0.55, melt_on_ice);
            let frost_rim = water_ice_edge * smoothstep(0.14, 0.70, rim_crystal) * (1.0 - melt_rim);
            let frost_col = vec3(0.90, 0.95, 0.99) * incident_pi * 1.08;
            let slush_rim = water_ice_edge * melt_rim * (0.50 + 0.50 * rim_crystal);
            let slush_refl = clamp(flat_fresnel * mix(0.75, 0.95, paths.mirror_coverage), 0.04, 0.55);
            let slush_col = mix(
                vec3(0.13, 0.21, 0.27) * incident_pi,
                env_refl,
                slush_refl,
            );
            light = mix(light, frost_col, frost_rim * 0.88);
            light = mix(light, slush_col, slush_rim * 0.72);
        }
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
