// A transported area already counts the gaps between patches. Break
// it into smaller pieces by rank. Further opacity masks would consume
// the same air again. The two clocks below carry rank and relief together.
fn wake_patch(p: vec2<f32>, area: f32, footprint: f32, grain: ptr<function, vec4<f32>>) -> f32 {
    // Hermite-filtered lattice noise has sigma = (26/35)/sqrt(12).
    // The pixel box removes variance in proportion to the gradient
    // energy (as in swash_cover). Leave 2% for sub-grain bubbles.
    let sizes = vec4(1.33, 3.77, 8.7, 24.1) * footprint;
    let weights = sqrt(0.245) * inverseSqrt(vec4(1.) + (7. / 13.) * sizes * sizes);
    let variance = dot(weights, weights);
    if variance < 0.001 {
        *grain = vec4(0., 0., 0., 1.);
        return area;
    }
    let a = foam_grain(1.33 * p + vec2(0., 13.));
    let b = foam_grain(3.77 * p - vec2(0., 50.));
    let q = p + 0.08 * vec2(a.x, b.x);
    let c = foam_grain(8.7 * q);
    let d = foam_grain(24.1 * q + 0.7 * c.x);
    // In a ranked texture the value is already a percentile. Use
    // it for one band of the patch distribution, so the authored
    // cells have both finer bubbles and larger moving gaps.
    var authored = 0.;
    var band = 0.;
    if pattern_side() > 1u {
        let span = 2.45 * footprint;
        let mip = log2(max(1., span * f32(pattern_side())));
        let value = pattern_value(2.45*q + 0.13*vec2(c.x,d.x), mip);
        band = 0.5 * inverseSqrt(1. + 72. * span * span);
        authored = band * film_quantile(clamp(value, 0.002, 0.998));
    }
    let energy = select(1., 0.75, pattern_side() > 1u);
    let scaled = weights * sqrt(energy);
    let detail = energy * variance + band*band;
    // Each coarse patch has a local fill. Spread it around the zero
    // contours of the two finer scales. This leaves narrow connected
    // rims at low fill and joins them into sheets at high fill.
    let noise = (sqrt(12.) * 35. / 26.) * (vec4(a.x,b.x,c.x,d.x) - 0.5) * scaled;
    let coarse = noise.x + noise.y + authored;
    let fine = noise.z + noise.w;
    let residual = 1. - dot(scaled.xy, scaled.xy) - band*band;
    let fill = gaussian_lower_tail((film_quantile(area) - coarse) * inverseSqrt(residual));
    let rank = abs(2. * gaussian_lower_tail(fine * inverseSqrt(residual)) - 1.);
    let thickness = 1. - 2. * min(1., rank / max(0.0001, fill));
    let missing = 1. - detail;
    let face = fine * inverseSqrt(fine * fine + missing);
    let normal = weights.x * a.yz + weights.y * b.yz + face * (weights.z * c.yz + weights.w * d.yz);
    *grain = vec4(0.78 * normal, detail * thickness, 1.);
    if area >= 1. { return 1.; }
    // Both tails count here. Integrate the unresolved fine variation
    // over the central interval containing exactly the local fill.
    let half_width = film_quantile(0.5 + 0.5 * fill) * sqrt(residual);
    let gain = inverseSqrt(missing);
    return gaussian_lower_tail((half_width - fine) * gain)
         - gaussian_lower_tail((-half_width - fine) * gain);
}

fn wake_reading(stocks: vec4<f32>, point: vec2<f32>, current: vec2<f32>, ambient: vec2<f32>, footprint: f32) -> Carriage {
    let eddy = wake_mixing(point, stocks, ambient);
    var drift = current + 0.027 * foam_settings.time_wind.zw + eddy.xy;
    for (var i = 0u; i < foam_settings.banks.z; i++) {
        let hull = foam_settings.hulls[i];
        if hull.extent_rate.w <= 0. && !hull_driven(hull) { continue; }
        let centre = hull.location_axis.xy - bitcast<f32>(foam_settings.window.w) * hull.velocity.xy;
        let at = point - centre;
        drift += propeller_wash(hull, at, current, footprint).xy;
        let reach = 5. + hull.extent_rate.x;
        if hull.extent_rate.z > 0. && dot(at, at) <= reach * reach {
            let axis = hull.location_axis.zw;
            let side = vec2(-axis.y, axis.x);
            let local = vec2(dot(at, axis), dot(at, side));
            let turn = transom_turn(hull, local, ambient, footprint, centre, 0.);
            drift += axis * turn.x + side * turn.y;
        }
    }
    // A disturbed patch renews faster than a drifting cap. At each
    // wrap the outgoing sample and its time derivative have zero weight.
    let time = water.carriage.w / 0.8;
    let reading = carried_points(point, drift, vec2(fract(time), 0.8));
    let cycle = u32(floor(time));
    let other = cycle + u32(fract(time) >= 0.5);
    let p = reading.first + foam_renewal(cycle, 11.);
    let q = reading.second + foam_renewal(other, 32.);
    return Carriage(p, q, reading.weight);
}

// The volume of air is per square metre. Patchy air at the same
// mean volume returns less light than a uniform cloud because optical
// depth saturates. Evaluate the dense part, then average the radiance.
fn plume_coverage(p: vec2<f32>, weights: vec4<f32>, threshold: f32, gain: f32) -> f32 {
    let a = foam_noise(p * 0.53);
    let b = foam_noise(vec2(0.8*p.x+0.6*p.y, 0.8*p.y-0.6*p.x) * 1.53 + 1.2*a);
    let c = foam_noise(p * 4.7 + vec2(b,a));
    let d = foam_noise(p * 13.9 + vec2(c,b));
    let signal = (sqrt(12.) * 35. / 26.) * dot(vec4(a,b,c,d)-0.5, weights);
    return gaussian_lower_tail((threshold - signal) * gain);
}

fn plume_area(air: f32, weight: f32) -> f32 {
    // At low concentrations assume five percent air inside a clump.
    // Randomly overlapping clumps merge. At full stock they must
    // fill the cell, so no dense column exceeds a unit of stock.
    let clump = 0.05 * AIR_SCALE / AIR_COLUMN;
    return mix(1., max(air, 1. - exp(-air / clump)), weight);
}

fn wake_plume(air: f32, carried: Carriage, footprint: f32, wet: f32) -> vec2<f32> {
    let area = plume_area(air, wet);
    if area >= 0.999 || air <= 0. { return vec2(1.); }
    let threshold = film_quantile(area);
    let span = footprint * vec4(0.53, 1.53, 4.7, 13.9);
    let weights = sqrt(0.20) * inverseSqrt(vec4(1.) + (7. / 13.) * span * span);
    let gain = inverseSqrt(1. - dot(weights, weights));
    let a = plume_coverage(carried.first, weights, threshold, gain);
    let b = plume_coverage(carried.second, weights, threshold, gain);
    return vec2(mix(b, a, carried.weight), 1. / area);
}

fn wake_lace(reading: Carriage, stocks: vec4<f32>, footprint: f32,
             grain: ptr<function, vec4<f32>>) -> f32 {
    let area = clamp(stocks.y + stocks.z, 0., 1.);
    if area <= 0.0001 { return area; }
    var film = 0.;
    var relief = vec4(0.);
    for (var second = 0u; second < 2u; second++) {
        var bubbles = vec4(0.);
        let read = wake_patch(select(reading.first, reading.second, second == 1u), area, footprint, &bubbles);
        let share = select(0., reading.weight, second == 1u);
        relief = mix(bubbles, relief, share);
        film = mix(read, film, share);
    }
    *grain = relief;
    return film;
}
