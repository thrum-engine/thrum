    let flow_gains = row.flow_gains;
    for (var band = 0; band < 2; band++) {
        let gain = flow_gains[band];
        if gain <= 0.0 { continue; }
        let scale = FLOW_PATCHES[band];
        let layer = FLOW_FIRST + band * 5;
        var m: FilteredLayer;
        for (var reading = 0u; reading < select(1u, 2u, motion.blend < 1.0); reading++) {
            let second = reading == 1u;
            let read = filtered_layer(cascades, periodic, select(motion.departure, motion.second, second) / scale,
                select(departure_dx, second_dx, second) / scale, select(departure_dy, second_dy, second) / scale, layer);
            let share = select(0.0, motion.blend, second);
            m.slope = mix(read.slope, m.slope, share);
            m.second = mix(read.second, m.second, share);
        }
        slope += gain * m.slope;
        covariance += gain * gain * (m.second - vec3(m.slope.x * m.slope.x, m.slope.x * m.slope.y, m.slope.y * m.slope.y));
    }
