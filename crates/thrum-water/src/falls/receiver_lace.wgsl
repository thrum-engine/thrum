    // Use the same world-space pattern on both sides of the receiving mouth.
    if ((fall_receiver_mask >> row.body) & 1u) != 0u {
        let plunge = river_foam_cover(stocks, point, row.current, vec4(0.0), footprint, true, 0.,
            water.carriage, water.crest_now.group.w);
        lace = plunge.x;
        *grain += vec4(plunge.zw, plunge.z + plunge.w, 0.0) * (1.0 - wet);
        air = min(1.0, air * plunge.y);
    } else
