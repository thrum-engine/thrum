// Extra direct light contributed by weather on forward surfaces:
// - Snow subsurface wrap scattering, cool-blue shadow bounce, and crisp sunlit micro-crystal glints.
// - Directional electric-blue lightning flash (vivid cyan-blue diffuse + gloss-gated vertical-bolt wet specular).

fn evaluate_weather_light(at: vec3<f32>, facing: vec3<f32>, base: vec3<f32>, metalness: f32,
                       roughness: f32, n: vec3<f32>, v: vec3<f32>, snow: f32, sun_factor: f32,
                       raw_sun: vec3<f32>) -> vec3<f32> {
    var extra = vec3(0.0);

    // 1. Snow subsurface scattering wrap, cool shadow bounce & crisp sunlit micro-crystal sparkles.
    if snow > 0.05 {
        // `raw_sun` is clear-sky atmospheric transmission (cached from the main Sun step) and
        // `sun_factor` is shadow-map visibility only. `environment_light.sky_diffuse[2].w != 0.0`
        // marks an active cloud overlay whose cosine-weighted sky cover lives in
        // `environment_light.sky_diffuse[4].w` (0 = clear, 1 = closed deck), while
        // `weather_local_cloud(at)` gates both wrap and sparkles on local cloud shadows
        // (returning 1.0 in no-cloud shader variants).
        let cloud_cover = select(
            0.0,
            clamp(environment_light.sky_diffuse[4].w, 0.0, 1.0),
            environment_light.sky_diffuse[2].w != 0.0,
        );
        let local_cloud_open = smoothstep(0.18, 0.58, weather_local_cloud(at));
        let wrap_sky_open = (1.0 - smoothstep(0.45, 0.85, cloud_cover)) * local_cloud_open;
        if wrap_sky_open > 0.005 {
            let l = light.direction_to_light.xyz;
            let nl = dot(n, l);
            if sun_factor > 0.005 {
                let sun_light = raw_sun * (sun_factor * wrap_sky_open);
                // Soft creamy-cool subsurface wrap around the solar terminator prevents harsh chalky snow
                // while preserving crisp sastrugi relief contrast inside direct sunlit wedges.
                let wrap = clamp((nl + 0.34) / 1.34, 0.0, 1.0) - max(nl, 0.0);
                extra += sun_light * base * vec3(0.72, 0.86, 1.0) * (max(wrap, 0.0) * 0.10 * snow / 3.14159265);
            }

            // Subtle cool-blue indirect sky bounce in shadowed snow troughs and cast shadows under direct sun.
            let shade_share = clamp(1.0 - sun_factor * smoothstep(-0.05, 0.25, nl), 0.0, 1.0) * wrap_sky_open;
            if shade_share > 0.01 {
                let sky_fill = ambient_source(vec3(0.0, 1.0, 0.0));
                extra += sky_fill * base * vec3(0.55, 0.78, 1.18) * (0.085 * shade_share * snow / 3.14159265);
            }

            // Crisp multi-layer pinpoint diamond ice-crystal glints strictly under sharp unclouded direct sunbeams
            // (zero overcast disco-glitter under snow decks, blizzards, shadows, or dusk/night).
            if snow > 0.25 && sun_factor > 0.45 && facing.y > 0.45 && environment_light.weather.weather_surface.w >= 1.0
                && nl > 0.02
            {
                let sparkle_sky_open = (1.0 - smoothstep(0.35, 0.65, cloud_cover)) * local_cloud_open;
                let sparkle_sun = raw_sun * (sun_factor * sparkle_sky_open);
                let direct_sun_lux = dot(sparkle_sun, vec3(0.2126, 0.7152, 0.0722));
                if direct_sun_lux > 14000.0 {
                    let dist = distance(at, view.camera_xyz_time.xyz);
                    if dist < 32.0 {
                        let snow_sun_fade = smoothstep(0.25, 0.62, snow)
                            * smoothstep(0.45, 0.72, sun_factor)
                            * smoothstep(14000.0, 28000.0, direct_sun_lux);
                        let hv_raw = l + v;
                        let half_vec = select(vec3(0.0, 1.0, 0.0), normalize(hv_raw), dot(hv_raw, hv_raw) > 1e-6);
                        // Two non-aligned rotated crystal layers keep diamond pinpoints legible across both
                        // foreground (2..16 m) and mid-ground snowdrifts (6..30 m) without grid lines.
                        var glint_rgb = vec3(0.0);
                        for (var layer = 0u; layer < 2u; layer++) {
                            let near_layer = layer == 0u;
                            let layer_fade = select(
                                smoothstep(2.0, 7.5, dist) * (1.0 - smoothstep(14.0, 32.0, dist)),
                                1.0 - smoothstep(5.5, 18.0, dist),
                                near_layer,
                            );
                            if layer_fade <= 0.005 { continue; }
                            let rot_xz = select(
                                vec2(at.x * 0.92 + at.z * 0.39, -at.x * 0.39 + at.z * 0.92),
                                vec2(at.x * 0.82 - at.z * 0.57, at.x * 0.57 + at.z * 0.82),
                                near_layer,
                            );
                            let freq = select(15.5, 32.0, near_layer);
                            let y_shift = select(vec2(-21.0, 17.0), vec2(37.0, -29.0), near_layer);
                            let grid_world = rot_xz * freq + at.y * y_shift;
                            let cell_world = vec2<i32>(floor(grid_world));
                            let local = fract(grid_world) - 0.5;
                            let cell_view = vec2<i32>(floor((rot_xz + v.xz * 0.42) * freq));
                            let h1 = rain_random(cell_world, select(131u, 83u, near_layer));
                            let h2 = rain_random(cell_view, select(149u, 97u, near_layer));
                            let jitter = (h1.xy - 0.5) * 0.56;
                            let radius = select(0.21, 0.25, near_layer);
                            let facet = 1.0 - smoothstep(0.02, radius, length(local - jitter));
                            // Ice platelets orient across upper hemisphere angles that catch low winter sun.
                            let phi = h1.x * 6.2831853 + (h2.x - 0.5) * 0.50;
                            let cos_t = 0.18 + 0.76 * h1.y;
                            let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
                            let micro_n = vec3(cos(phi) * sin_t, cos_t, sin(phi) * sin_t);
                            let spec_exp = select(60.0, 48.0, near_layer);
                            let density_cut = select(0.56, 0.48, near_layer);
                            let spark = pow(max(dot(micro_n, half_vec), 0.0), spec_exp)
                                * step(density_cut, h1.z) * facet * layer_fade;
                            // Crisp icy diamond white-blue with subtle prismatic fire per crystal.
                            let prism = mix(vec3(0.94, 1.03, 1.18), vec3(1.12, 1.06, 0.95), h2.y);
                            glint_rgb += prism * spark;
                        }
                        extra += sparkle_sun * min(glint_rgb, vec3(1.35)) * (snow_sun_fade * 13.5);
                    }
                }
            }
        }
    }

    // 2. Dramatic directional electric-blue lightning flash:
    //    - Photometric night-key scaling keeps daytime/twilight flash identical while scaling
    //      pitch-dark nocturnal strikes cleanly alongside warm indoor/outdoor practical lamps.
    //    - Hardware RT visibility (`weather_flash_vis`) casts crisp outdoor shadows and indoor
    //      window-mullion shafts (falling back to precipitation shelter when rays are absent).
    //    - Instant sky/window bounce fill (`weather_flash_sky_fill`) adds cool electric-blue
    //      storm atmosphere without persistent probe ghosting (0.0 in closed windowless rooms).
    let flash_power = environment_light.weather.weather_flash.w;
    if flash_power > 0.001 {
        let strike_at = environment_light.weather.weather_flash.xyz;
        let to_bolt_xz = strike_at.xz - at.xz;
        let horiz_dist = max(length(to_bolt_xz), 1.0);
        let sky_rgb = select(
            light.ambient_irradiance.rgb,
            environment_light.horizontal_irradiance.rgb,
            environment_light.horizontal_irradiance.w != 0.0,
        );
        let sky_lux = dot(sky_rgb, vec3(0.2126, 0.7152, 0.0722));
        let day_share = smoothstep(2.0, 600.0, sky_lux);
        // Aim nocturnal ground-strike rays toward the lower trunk (~19 deg elevation for 25..45 m
        // bolts) so shafts clear window sills and tabletops cleanly to paint crisp mullion bars
        // across foreground oak floors and opposite walls, while blending back to ~21 deg in
        // twilight/daytime so bright-sky ground-flash incidence stays unchanged; keep intra-cloud
        // sheet flashes high inside the storm deck.
        let ground_dy = mix(
            clamp(horiz_dist * 0.34, 6.0, 26.0),
            clamp(horiz_dist * 0.38, 6.0, 32.0),
            day_share,
        );
        let bolt_dy = select(
            ground_dy,
            clamp(strike_at.y * 0.35, 18.0, 55.0),
            strike_at.y > 160.0,
        );
        let bolt_vec = vec3(strike_at.x, at.y + bolt_dy, strike_at.z) - at;
        let bolt_dist = max(length(bolt_vec), 0.1);
        let l_flash = bolt_vec / bolt_dist;
        let ci = clamp(dot(n, l_flash), 0.0, 1.0);
        let co = clamp(dot(n, v), 0.0, 1.0);

        let dist2 = horiz_dist * horiz_dist + 900.0;
        let atten = 1.0 / (1.0 + dist2 / 14000.0);
        let flash_lux = flash_power * (2400.0 + 7200.0 * atten) * mix(0.00050, 1.0, day_share);

        // Soft cool electric-blue storm-sky / window bounce fill (zero inside windowless rooms).
        let sky_fill = weather_flash_sky_fill(at, facing, l_flash);
        if sky_fill > 0.001 {
            let fill_tint = mix(vec3(0.28, 0.58, 1.38), vec3(0.38, 0.66, 1.25), day_share);
            let fill_weight = mix(0.16, 0.24, day_share);
            let fill_raw = (1.0 - metalness) * base * (1.0 / 3.14159265)
                * fill_tint * (flash_lux * fill_weight * sky_fill);
            let fill_luma = dot(fill_raw, vec3(0.2126, 0.7152, 0.0722));
            let fill_limit = max(flash_lux * 0.055 * sky_fill, 1e-3);
            extra += fill_raw / (1.0 + fill_luma / fill_limit);
        }

        // Gate vertical-shaft specular by gloss so puddles, wet steel, and smooth pavers catch
        // crisp bolt streaks, satin floors (roughness ~ 0.45..0.68) catch grazing dielectric
        // Fresnel lightning reflections inside window shafts, and matte surfaces (roughness >= 0.80:
        // plaster, foliage, meadow soil, sandbanks, snow) receive diffuse cyan-blue flash alone.
        let gloss_gate = 1.0 - smoothstep(0.16, 0.36, roughness);
        let damp_sheen = 1.0 - smoothstep(0.42, 0.78, roughness);
        let blinn_gate = 1.0 - smoothstep(0.12, 0.25, roughness);
        let sheen_allow = clamp(surface_sheen, 0.0, 1.0);
        let ggx_weight = mix(0.55 * damp_sheen, 1.35, gloss_gate) * sheen_allow;
        let want_spec = co > 0.0 && ggx_weight > 0.001;
        if ci > 0.0 || want_spec {
            let direct_vis = weather_flash_vis(at, facing, l_flash, bolt_dist, sky_fill);
            if direct_vis > 0.001 {
                // Window-framed indoor shafts stand out dramatically against dark lamplit rooms
                // while open-sky outdoor ground and wet sandbanks stay moody dark midnight blue.
                let indoor_shaft_boost = mix(
                    1.0,
                    4.6,
                    (1.0 - day_share) * (1.0 - smoothstep(0.18, 0.55, sky_fill)),
                );
                let direct_lux = flash_lux * direct_vis * indoor_shaft_boost;
                let flash_tint = mix(vec3(0.40, 0.72, 1.48), vec3(0.46, 0.74, 1.28), day_share);
                let flash_rad = flash_tint * direct_lux;
                let f0 = mix(vec3(0.04), base, metalness);
                if ci > 0.0 {
                    let hv_d = l_flash + v;
                    let h_d = select(v, normalize(hv_d), dot(hv_d, hv_d) > 1e-6);
                    let fp_d = pow(clamp(1.0 - dot(v, h_d), 0.0, 1.0), 5.0);
                    let fresnel_d = f0 + (vec3(1.0) - f0) * fp_d;
                    let diffuse_flash = (1.0 - metalness) * (vec3(1.0) - fresnel_d) * base
                        * (ci / 3.14159265) * flash_rad;
                    // Color-preserving luminance soft-knee keeps lightning diffuse vivid cyan-blue
                    // without ever clipping terrain or indoor walls into blown-out white chrome.
                    let diff_luma = dot(diffuse_flash, vec3(0.2126, 0.7152, 0.0722));
                    let diff_limit = max(direct_lux * 0.14, 1e-3);
                    extra += diffuse_flash / (1.0 + diff_luma / diff_limit);
                }
                if want_spec {
                    // Specular representative point lies along the vertical plasma shaft closest to the
                    // reflection ray so flat wet puddles, stone pavers, and steel catch crisp electric-blue streaks.
                    let r = reflect(-v, n);
                    let r_xz_len = max(length(r.xz), 0.08);
                    let y_lo = select(at.y + 1.5, at.y + 45.0, strike_at.y > 160.0);
                    let y_hi = max(strike_at.y, y_lo + 12.0);
                    let y_spec = clamp(at.y + horiz_dist * (r.y / r_xz_len), y_lo, y_hi);
                    let l_spec = normalize(vec3(strike_at.x, y_spec, strike_at.z) - at);
                    let ci_spec = clamp(dot(n, l_spec), 0.0, 1.0);
                    if ci_spec > 0.0 {
                        let hv_s = l_spec + v;
                        let h_spec = select(v, normalize(hv_s), dot(hv_s, hv_s) > 1e-6);
                        let fp_spec = pow(clamp(1.0 - dot(v, h_spec), 0.0, 1.0), 5.0);
                        let fresnel_spec = f0 + (vec3(1.0) - f0) * fp_spec;
                        let full_brdf = direct_brdf(
                            base, metalness, max(roughness, 0.08), n, l_spec, v, flash_rad, h_spec, fp_spec
                        );
                        let spec_diff_sub = (1.0 - metalness) * (vec3(1.0) - fresnel_spec) * base
                            * (ci_spec / 3.14159265) * flash_rad;
                        let ggx_spec = max(full_brdf - spec_diff_sub, vec3(0.0));
                        let cam_dist = distance(at, view.camera_xyz_time.xyz);
                        let spike_dist_fade = 1.0 - smoothstep(24.0, 52.0, cam_dist);
                        let wet_spike = blinn_gate * mix(0.25, 1.0, direct_vis) * sheen_allow
                            * spike_dist_fade * mix(0.40, 1.0, day_share);
                        let nh_spec = clamp(dot(n, h_spec), 0.0, 1.0);
                        let blinn_exp = mix(48.0, 150.0, 1.0 - smoothstep(0.03, 0.25, roughness));
                        let blinn_spike = pow(nh_spec, blinn_exp)
                            * mix(0.30, 1.55, 1.0 - smoothstep(0.03, 0.25, roughness))
                            * max(fresnel_spec.b, 0.08) * wet_spike * flash_rad;
                        let raw_spec = ggx_spec * ggx_weight + blinn_spike;
                        let spec_luma = dot(raw_spec, vec3(0.2126, 0.7152, 0.0722));
                        let spec_limit = max(direct_lux * mix(0.20, 0.72, gloss_gate), 1e-3);
                        extra += raw_spec / (1.0 + spec_luma / spec_limit);
                    }
                }
            }
        }
    }

    return extra;
}
