    if hollow_surface {
        let optics = hollows_optical_type(body_index, input.rest);
        let sediment = optics.sediment;
        let ray = refract(-v, n, 1.0 / 1.333);
        let water_path = paths.edge_depth / max(0.08, -ray.y);
        let scattered = 1.0 - exp(-sediment.w * water_path);
        let sediment_light = incident * sediment.rgb / 3.14159265;
        // The common optics already contain the clear-water path. Use the
        // submerged bed's colour and replace light lost to sediment.
        // Follow a small beam from the moving surface down to the bed.
        // Changes in the area it covers concentrate or dilute direct light.
        var bed_light = optics.bed_tint * paths.behind;
        if l.y > 0.0 && sun_visibility > 0.0 && dot(wake_slope,wake_slope) > 0.00000001 {
            let beam = refract(-l, normalize(vec3f(-wake_slope.x,1.0,-wake_slope.y)), 1.0/1.333);
            let bx = refract(-l, normalize(vec3f(-wake_slope.x-wake_dx.x,1.0,-wake_slope.y-wake_dx.y)), 1.0/1.333);
            let by = refract(-l, normalize(vec3f(-wake_slope.x-wake_dy.x,1.0,-wake_slope.y-wake_dy.y)), 1.0/1.333);
            let D = min(0.35, paths.edge_depth);
            let offset = D * beam.xz / max(0.2, -beam.y);
            let u = dx + (D + dot(wake_slope,dx)) * bx.xz / max(0.2,-bx.y) - offset;
            let w = dy + (D + dot(wake_slope,dy)) * by.xz / max(0.2,-by.y) - offset;
            let area = abs(dx.x*dy.y - dx.y*dy.x);
            let spread = abs(u.x*w.y - u.y*w.x) / max(area,1e-10);
            let cos_light = max(0.0,l.y-dot(l.xz,wake_slope));
            let beam_gain = cos_light * (1.0 + 0.65*tanh((1.0-spread)/0.65));
            bed_light *= 1.0 + (beam_gain-l.y)*incident_beam/max(vec3f(0.0001),incident);
        }
        let submerged = mix(bed_light, sediment_light, scattered);
        light += (1.0 - fresnel) * paths.transmission * (submerged - paths.behind);
    }
