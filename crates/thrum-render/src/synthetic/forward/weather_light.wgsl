// Extra direct light contributed by weather on forward surfaces:
// - Snow subsurface wrap scattering and view-aligned micro-crystal sparkles in direct sunlight.
// - Instantaneous HDR lightning flash illumination (diffuse + specular) across wet, snowy, and dry surfaces.

fn weather_extra_light(at: vec3<f32>, facing: vec3<f32>, base: vec3<f32>, metalness: f32,
                       roughness: f32, n: vec3<f32>, v: vec3<f32>, snow: f32, sun_factor: f32) -> vec3<f32> {
    var extra = vec3(0.0);

    // 1. Snow subsurface scattering wrap & micro-crystal sparkle glints.
    if snow > 0.05 {
        let l = light.direction_to_light.xyz;
        let sun_light = sun_irradiance(at) * sun_factor;
        // Soft wrapped diffuse simulates light penetrating and scattering within snow grains.
        let nl = dot(n, l);
        let wrap = clamp((nl + 0.45) / 1.45, 0.0, 1.0) - max(nl, 0.0);
        extra += sun_light * base * vec3(0.76, 0.88, 1.0) * (max(wrap, 0.0) * 0.16 * snow / 3.14159265);

        // Hybrid world+view ice-crystal micro-glitter on Medium+ quality within 28 m.
        let dist = distance(at, view.camera_xyz_time.xyz);
        if shadows.weather_surface.w >= 1.0 && dist < 28.0 && nl > 0.02 {
            let fade = (1.0 - smoothstep(10.0, 28.0, dist)) * snow;
            let cell_world = vec2<i32>(floor(at.xz * 42.0 + at.y * 17.0));
            let cell_view = vec2<i32>(floor((at.xz + v.xz * 0.65) * 37.0));
            let h1 = rain_random(cell_world, 83u);
            let h2 = rain_random(cell_view, 97u);
            let micro_n = normalize(vec3(h1.x - 0.5, 0.85, h1.y - 0.5) + vec3(h2.x - 0.5, 0.0, h2.y - 0.5) * 0.55);
            let half_vec = normalize(l + v);
            let glint = pow(max(dot(micro_n, half_vec), 0.0), 96.0) * step(0.86, h1.z);
            extra += sun_light * vec3(1.0, 0.98, 0.95) * (glint * fade * 2.8);
        }
    }

    // 2. Lightning strike direct + specular flash.
    let flash_power = shadows.weather_flash.w;
    if flash_power > 0.001 {
        let strike_at = shadows.weather_flash.xyz;
        let to_bolt = strike_at - at;
        let dist2 = dot(to_bolt, to_bolt);
        let l_bolt = to_bolt / sqrt(max(dist2, 1.0));
        // Combine directional bolt light with broad overhead sheet-lightning sky flash.
        let l_flash = normalize(mix(vec3(0.0, 1.0, 0.0), l_bolt, 0.65));
        let atten = 1.0 / (1.0 + dist2 / 22000.0);
        // Scale flash relative to daylight/night exposure so storms flare dramatically day or night.
        let flash_lux = flash_power * (12000.0 + 38000.0 * atten);
        let flash_rad = vec3(0.74, 0.86, 1.05) * flash_lux;
        let hv = l_flash + v;
        let h_flash = select(v, normalize(hv), dot(hv, hv) > 1e-6);
        let fp = pow(clamp(1.0 - dot(v, h_flash), 0.0, 1.0), 5.0);
        // Slightly shelter indoor areas under roofs from direct bolt flash while letting bounce/spill in.
        let roof_open = mix(0.22, 1.0, rain_reach(at, facing).open);
        extra += direct_brdf(base, metalness, roughness, n, l_flash, v, flash_rad * roof_open, h_flash, fp);
    }

    return extra;
}
