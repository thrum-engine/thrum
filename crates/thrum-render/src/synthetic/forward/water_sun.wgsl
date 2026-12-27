    let path = sun_path(input.world_position, light.direction_to_light.xyz);
    var sun_factor = path.factor;
    if shadowed {
        // Where water runs out, its surface lies in the bank's own shadow texels, and under a low Sun
        // the bank would cast a dashed line along the shore. There the bank answers for itself.
        let deep = select(0.0, smoothstep(0.04, 0.2, path.exit.y - input.world_position.y), path.submerged);
        var visible = 0.0;
        if sun_met(deep < 1.0 && faces_sun(n, receiver), receiver, input.position) {
            visible = sun_visibility(input,receiver);
            sun_shares = false;
        }
        sun_factor *= visible;
        if deep > 0.0 {
            // The solar disc and unresolved normal variance broaden the
            // direct beam. Approximate the remaining forward scatter by
            // a wider cone, attenuating only the focused part of the light.
            let wet = distance(path.exit, receiver.position);
            let spread = min(0.07, 0.00465 + 0.35 * sun_path_mapping.sun.w + 0.025 * wet / (wet + 2.));
            let direct = submerged_beam(receiver.position, path.exit, receiver.dx, receiver.dy, spread);
            let scatter = 1. - exp(-wet * sun_path_mapping.outside_column.y);
            var ambient = direct;
            if scatter > 0.0 {
                ambient = submerged_beam(receiver.position, path.exit, receiver.dx, receiver.dy, 0.28);
            }
            // The provider already attenuated the caustic contrast.
            // Replace the unfocused share instead of adding it twice.
            let scattered = min(path.factor, scatter);
            let bed = (path.factor - scattered) * direct + scattered * ambient;
            sun_factor = mix(sun_factor, bed, deep);
        }
    }
    let submerged = path.submerged;
