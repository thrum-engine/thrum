    // Falling sheets outrun gravity waves in the shallows. Keep the
    // resolved mean slope and filter the short waves into the highlight.
    let pool = map.bodies[surface_body(input.body)];
    if pool.layers.x == 1u && pool.layers.z != 0u && dot(row.current, row.current) > 0.0001 {
        let depth = max(row.level - row.bed, 0.0);
        let speed2 = dot(row.current, row.current);
        let froude2 = speed2 / (9.81 * max(0.01, depth));
        let wet = smoothstep(0.0, 0.025, depth);
        let run = smoothstep(0.0, 0.035, abs(row.level - (pool.level.x + pool.level.y)));
        // At the approach to the crest the upstream surface is level.
        // Fade in the bed grade across the acceleration to critical flow.
        let acceleration = smoothstep(0.20, 1.65, froude2);
        slope += wet * run * acceleration * spill_gradient(map_cell(input.rest), pool);
        let power = 0.020 * wet * smoothstep(0.05, 0.95, speed2) * froude2 / (1.0 + froude2);
        let span = sqrt((dot(dx, dx) + dot(dy, dy)) / 6.0);
        let ripple = foam_agitation(input.world.xz, row.current, span, power);
        slope += ripple.xy;
        covariance += vec3(ripple.z, 0.0, ripple.z);
    }
