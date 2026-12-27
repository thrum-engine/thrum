    // A few centimetres of water leave little height for the flow
    // bands. Short capillary-gravity waves still fit, excited by the
    // current over the bed. The velocity head sets their strength.
    let stream_depth = row.level - row.bed;
    let river_weight = river_bed_weight(input.world.xz, row);
    if river_weight > 0.0 && stream_depth < 0.21 && stream_depth > 0.0 {
        let speed2 = dot(row.current, row.current);
        let wet = smoothstep(0.0, 0.012, stream_depth);
        let shallow = 1.0 - smoothstep(0.055, 0.21, stream_depth);
        let strength = speed2 / (speed2 + 9.81 * max(0.01, stream_depth));
        let span = sqrt(abs(dx.x * dy.y - dx.y * dy.x) / 3.0);
        let energy = 0.031 * strength * wet * shallow * river_weight;
        if energy > 0.00005 {
            let ripple = foam_agitation(input.world.xz, row.current, span, energy);
            slope += ripple.xy;
            covariance += vec3(ripple.z, 0.0, ripple.z);
        }
    }
