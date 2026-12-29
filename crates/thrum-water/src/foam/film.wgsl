    // The youngest film froths in a continuous front before the holes in
    // the pattern resolve. The same stock then opens out into the wash.
    var front = 0.0;
    if !sheets && SURF_CACHE_ENABLED && (face > 0.0 || incline > 0.0) {
        // The stocks live on the horizontal transport grid. Read their
        // presence there, then pattern fresh froth on the material sheet.
        // The two sides of a curl can overlap in xz without repeating the
        // same band across its height.
        let stock = smoothstep(0.002, 0.032, fresh_front);
        let sheet_place = select(rest + vec2(0.81, -0.58) * point.y,
            rest + 0.13 * point.xz + vec2(0.16, 0.29)*point.y, PLUNGING_SURF);
        let churn = 0.66 * foam_noise(sheet_place * 2.1)
            + 0.34 * foam_noise(sheet_place * 6.2 + 29.0);
        let detail = mix(churn, 0.5, smoothstep(0.15, 0.85, footprint));
        let cover = mix(0.68, 0.98, smoothstep(0.14, 0.86, detail));
        let roll = select(0.0, smoothstep(0.003, 0.18, face), folded);
        let local = max(roll, smoothstep(0.0, 0.95, face)) * cover;
        // The distant estimate has no resolved underside. Read its cross
        // section directly so a thin tail does not turn into an opaque cap.
        let filtered = face * mix(0.62, 0.90, detail);
        front = mix(local, filtered, smoothstep(0.36, 0.96, distant)) * stock;
        // Carry the film down the rising sheet without stretching the
        // high-contrast holes of the horizontal wash along the fold.
        let field_cover = sqrt(clamp(stocks.y + stocks.z, 0.0, 1.0));
        let sheet_lace = field_cover * mix(0.22, 0.52, detail);
        let on_sheet = max(incline, smoothstep(0.02, 0.30, face) * stock) * (1.0 - distant);
        lace = mix(lace, sheet_lace, on_sheet);
        if PLUNGING_SURF && (front > 0.003 || on_sheet > 0.02) {
            // The plunging sheet carries its own local bubbles. A column
            // of air can otherwise project the same white stripe onto
            // both the roof of a hollow wave and its floor.
            let fine = 1.0 - smoothstep(0.024, 0.36, footprint);
            let roll_uv = rest * 1.14 + vec2(0.04, 0.16) * point.y;
            let filaments = foam_noise(roll_uv * vec2(3.2, 6.8) + churn);
            let grain = foam_noise(roll_uv * vec2(14.0, 26.0) + vec2(1.7 * filaments, 1.15 * detail));
            let gaps = smoothstep(0.25, 0.69, 0.42 * filaments + 0.34 * detail + 0.24 * grain);
            let froth = mix(0.75, 0.14 + 0.86 * gaps, fine);
            front *= froth;
            lace *= mix(1.0, froth, on_sheet);
        }
    }
    return vec4(air, max(mix(lace, wake, wet), front), fresh_share(sample.stocks), stocks.w);
}
