// Extra direct light contributed by weather on forward surfaces:
// - Snow subsurface wrap scattering, cool-blue shadow bounce, and crisp sunlit micro-crystal glints.
// - Directional electric-blue lightning flash (vivid cyan-blue diffuse + vertical-bolt wet specular).

fn weather_extra_light(at: vec3<f32>, facing: vec3<f32>, base: vec3<f32>, metalness: f32,
                       roughness: f32, n: vec3<f32>, v: vec3<f32>, snow: f32, sun_factor: f32) -> vec3<f32> {
    var extra = vec3(0.0);

    // 1. Snow subsurface scattering wrap, cool shadow bounce & crisp sunlit micro-crystal sparkles.
    if snow > 0.05 {
        let l = light.direction_to_light.xyz;
        let sun_light = sun_irradiance(at) * sun_factor;
        let nl = dot(n, l);
        // Soft creamy-cool subsurface wrap around the solar terminator prevents harsh chalky snow.
        let wrap = clamp((nl + 0.42) / 1.42, 0.0, 1.0) - max(nl, 0.0);
        extra += sun_light * base * vec3(0.72, 0.86, 1.0) * (max(wrap, 0.0) * 0.13 * snow / 3.14159265);

        // Subtle cool-blue indirect sky bounce in shadowed snow troughs and cast shadows.
        let shade_share = clamp(1.0 - sun_factor * smoothstep(-0.05, 0.25, nl), 0.0, 1.0);
        if shade_share > 0.01 {
            let sky_fill = ambient_source(vec3(0.0, 1.0, 0.0));
            extra += sky_fill * base * vec3(0.55, 0.78, 1.18) * (0.065 * shade_share * snow / 3.14159265);
        }

        // Crisp multi-layer pinpoint diamond ice-crystal glints on directly sunlit exposed snow.
        if snow > 0.25 && sun_factor > 0.12 && facing.y > 0.45 && shadows.weather_surface.w >= 1.0 && nl > 0.02 {
            let dist = distance(at, view.camera_xyz_time.xyz);
            if dist < 32.0 {
                let snow_sun_fade = smoothstep(0.25, 0.62, snow) * smoothstep(0.12, 0.45, sun_factor);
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
                extra += sun_light * min(glint_rgb, vec3(1.35)) * (snow_sun_fade * 12.5);
            }
        }
    }

    // 2. Dramatic directional electric-blue lightning flash: vivid cyan-blue diffuse + vertical-bolt wet specular.
    let flash_power = shadows.weather_flash.w;
    if flash_power > 0.001 {
        let strike_at = shadows.weather_flash.xyz;
        let to_bolt_xz = strike_at.xz - at.xz;
        let horiz_dist = max(length(to_bolt_xz), 1.0);
        // Diffuse directional axis aims at the luminous lower-mid lightning trunk so bolt-facing
        // ground, roofs, and walls flash dramatically while away-facing sides stay dark and moody.
        let bolt_mid_y = at.y + clamp(strike_at.y * 0.42, 18.0, 55.0);
        let l_flash = normalize(vec3(strike_at.x, bolt_mid_y, strike_at.z) - at);
        // Specular representative point lies along the vertical plasma shaft closest to the
        // reflection ray so flat wet puddles, stone pavers, and roofs catch crisp electric-blue streaks.
        let r = reflect(-v, n);
        let r_xz_len = max(length(r.xz), 0.08);
        let y_lo = select(at.y + 1.5, at.y + 45.0, strike_at.y > 160.0);
        let y_hi = max(strike_at.y, y_lo + 12.0);
        let y_spec = clamp(at.y + horiz_dist * (r.y / r_xz_len), y_lo, y_hi);
        let l_spec = normalize(vec3(strike_at.x, y_spec, strike_at.z) - at);
        let ci = clamp(dot(n, l_flash), 0.0, 1.0);
        let ci_spec = clamp(dot(n, l_spec), 0.0, 1.0);
        let co = clamp(dot(n, v), 0.0, 1.0);
        if ci > 0.0 || (ci_spec > 0.0 && co > 0.0) {
            let dist2 = horiz_dist * horiz_dist + 900.0;
            let atten = 1.0 / (1.0 + dist2 / 14000.0);
            let flash_lux = flash_power * (2400.0 + 7200.0 * atten);
            let roof_open = mix(0.08, 1.0, rain_reach_ex(at, facing, false).open);
            let flash_rad = vec3(0.46, 0.74, 1.28) * (flash_lux * roof_open);
            let f0 = mix(vec3(0.04), base, metalness);
            if ci > 0.0 {
                let hv_d = l_flash + v;
                let h_d = select(v, normalize(hv_d), dot(hv_d, hv_d) > 1e-6);
                let fp_d = pow(clamp(1.0 - dot(v, h_d), 0.0, 1.0), 5.0);
                let fresnel_d = f0 + (vec3(1.0) - f0) * fp_d;
                extra += (1.0 - metalness) * (vec3(1.0) - fresnel_d) * base * (ci / 3.14159265) * flash_rad;
            }
            if ci_spec > 0.0 && co > 0.0 {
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
                let wet_gloss = (1.0 - smoothstep(0.06, 0.48, roughness)) * mix(0.25, 1.0, roof_open);
                let nh_spec = clamp(dot(n, h_spec), 0.0, 1.0);
                let blinn_exp = mix(24.0, 140.0, 1.0 - smoothstep(0.03, 0.38, roughness));
                let blinn_spike = pow(nh_spec, blinn_exp)
                    * mix(0.32, 1.65, 1.0 - smoothstep(0.03, 0.35, roughness))
                    * max(fresnel_spec.b, 0.08) * wet_gloss * flash_rad;
                let raw_spec = ggx_spec * 1.45 + blinn_spike;
                let spec_limit = max(flash_lux * roof_open * 1.8, 1.0);
                extra += raw_spec / (vec3(1.0) + raw_spec / spec_limit);
            }
        }
    }

    return extra;
}
