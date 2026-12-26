// Extra direct light contributed by weather on forward surfaces:
// - Snow subsurface wrap scattering, cool-blue shadow bounce, and fine sunlit micro-crystal glints.
// - Exposure-balanced directional lightning flash (restrained cool diffuse + crisp wet specular).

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

        // Fine distance-faded pinpoint ice-crystal glints ONLY on directly sunlit exposed snow.
        if snow > 0.30 && sun_factor > 0.25 && facing.y > 0.50 && shadows.weather_surface.w >= 1.0 && nl > 0.05 {
            let dist = distance(at, view.camera_xyz_time.xyz);
            if dist < 22.0 {
                let fade = (1.0 - smoothstep(5.0, 22.0, dist))
                    * smoothstep(0.30, 0.72, snow)
                    * smoothstep(0.25, 0.65, sun_factor);
                let grid_world = at.xz * 124.0 + vec2(at.y * 47.0, -at.y * 31.0);
                let cell_world = vec2<i32>(floor(grid_world));
                let local = fract(grid_world) - 0.5;
                let cell_view = vec2<i32>(floor((at.xz + v.xz * 0.45) * 102.0));
                let h1 = rain_random(cell_world, 83u);
                let h2 = rain_random(cell_view, 97u);
                // Jittered tiny pinpoint crystal facet prevents aligned dots or broad glare smears.
                let jitter = (h1.xy - 0.5) * 0.52;
                let facet = 1.0 - smoothstep(0.02, 0.15, length(local - jitter));
                // Isotropic upper-hemisphere micro-facet orientation keeps glints scattered cleanly.
                let micro_n = normalize(vec3(
                    (h1.x - 0.5) * 1.4 + (h2.x - 0.5) * 0.45,
                    0.55 + 0.45 * h2.z,
                    (h1.y - 0.5) * 1.4 + (h2.y - 0.5) * 0.45,
                ));
                let half_vec = normalize(l + v);
                let glint = pow(max(dot(micro_n, half_vec), 0.0), 320.0) * step(0.935, h1.z) * facet;
                extra += sun_light * vec3(0.98, 0.99, 1.04) * (glint * fade * 2.8);
            }
        }
    }

    // 2. Twilight-safe lightning flash: crisp directional wet specular + restrained cool diffuse.
    let flash_power = shadows.weather_flash.w;
    if flash_power > 0.001 {
        let strike_at = shadows.weather_flash.xyz;
        let to_bolt = strike_at - at;
        let dist2 = dot(to_bolt, to_bolt);
        let l_bolt = to_bolt / sqrt(max(dist2, 1.0));
        // Bias strongly toward the bolt so faces turned away remain dark and brooding.
        let l_flash = normalize(mix(vec3(0.0, 1.0, 0.0), l_bolt, 0.78));
        let ci = clamp(dot(n, l_flash), 0.0, 1.0);
        let co = clamp(dot(n, v), 0.0, 1.0);
        if ci > 0.0 && co > 0.0 {
            let atten = 1.0 / (1.0 + dist2 / 14000.0);
            let flash_lux = flash_power * (1200.0 + 3800.0 * atten);
            let roof_open = mix(0.14, 1.0, rain_reach_ex(at, facing, false).open);
            let flash_rad = vec3(0.72, 0.85, 1.08) * (flash_lux * roof_open);
            let hv = l_flash + v;
            let h_flash = select(v, normalize(hv), dot(hv, hv) > 1e-6);
            let fp = pow(clamp(1.0 - dot(v, h_flash), 0.0, 1.0), 5.0);
            let full_brdf = direct_brdf(base, metalness, roughness, n, l_flash, v, flash_rad, h_flash, fp);
            let f0 = mix(vec3(0.04), base, metalness);
            let fresnel = f0 + (vec3(1.0) - f0) * fp;
            let diffuse_part = (1.0 - metalness) * (vec3(1.0) - fresnel) * base * (ci / 3.14159265) * flash_rad;
            let spec_part = max(full_brdf - diffuse_part, vec3(0.0));
            extra += diffuse_part * 0.45 + spec_part * 1.15;
        }
    }

    return extra;
}
