    // The swash, authored ranks and tracked river patterns carry their
    // own breakup. Fade into that response at the edge of a slick.
    let churn = max(smoothstep(0.010, 0.10, stocks.w),
        smoothstep(0.05, 0.36, stocks.x) * (1.0 - smoothstep(0.0, 5.0, length(foam_settings.time_wind.zw))));
    if churn > 0.0 {
        let bubbles = point.xz * vec2(1.33, 2.80) + vec2(1.8 * stocks.x, 2.3 * stocks.w);
        let pockets = 0.79 * foam_noise(bubbles) + 0.21 * foam_noise(bubbles * 2.63 + 17.0);
        let porous = mix(0.14, 0.94, smoothstep(0.32, 0.66, pockets));
        stocks = vec4(stocks.x, stocks.y * mix(1.0, porous, churn),
            stocks.z * mix(1.0, porous, churn), stocks.w);
    }
