// Only the small convolution kernel rotates with the current. Rotating
// the whole coordinate would drag remote water through the bend.
fn river_foam_grain(point: vec2<f32>, direction: vec2<f32>, fine: vec2<f32>) -> vec4<f32> {
    let cluster_field = foam_noise(point * 3.5 + vec2(19.7,5.3));
    let grain = point * 11.6 + vec2(1.18,-0.83)*cluster_field;
    let along = direction * 0.87;
    let thread = 0.27 * foam_noise(grain - along)
        + 0.46 * foam_noise(grain)
        + 0.27 * foam_noise(grain + along);
    // Renew both edges and openings on the same pair of material readings.
    // Successive scales lose contrast when a pixel covers their spacing.
    var pores = 0.5;
    var bubbles = 0.5;
    if fine.x>0.0 {
        let q = vec2(0.8*point.x-0.6*point.y,0.6*point.x+0.8*point.y);
        pores = foam_noise(38.0*q+vec2(1.68*thread,1.31*cluster_field));
        if fine.y>0.0 {
            bubbles=foam_noise(121.0*point+vec2(1.8*pores,0.7*thread));
        }
    }
    return vec4(thread,cluster_field,pores,bubbles);
}

fn river_foam_cover(stocks: vec4<f32>, point: vec2<f32>, current: vec2<f32>, track: vec4<f32>, footprint: f32, plunge: bool, roll: f32) -> vec4<f32> {
    let cover = clamp(stocks.y + 0.16 * stocks.z, 0.0, 1.0);
    if cover < 0.0001 { return vec4(0.0, 1.0, 0.0, 0.0); }

    // Phase is continuous across the chart but varies from one part of a
    // trail to another. A reading changes its seed only at zero weight.
    var span = water.carriage.y;
    var clock = vec2(water.carriage.x, water.carriage.z);
    if track.w < 0.0 {
        // Keep the distance a lace reading covers in a sheared current
        // within the chart's bound on spatial deformation.
        span = min(span, track.z);
        let cycles = water.carriage.w / span;
        clock = vec2(fract(cycles), floor(cycles) % 256.0);
    }
    let phase = clock.x + 2.0 * foam_noise(point * 0.23 + vec2(27.0, 45.0));
    let reading = carried_points(point, current, vec2(phase, span));
    let cycle = u32(clock.y + floor(phase));
    let other = cycle + u32(fract(phase) >= 0.5);
    let direction = current / max(0.05, length(current));
    let fine = 1.0-smoothstep(vec2(0.009,0.003),vec2(0.044,0.014),vec2(footprint));
    let a = river_foam_grain(reading.first + foam_renewal(cycle, 11.0), direction, fine);
    let b = river_foam_grain(reading.second + foam_renewal(other, 32.0), direction, fine);
    // Renew the noise before taking the thread and opening contours.
    // Blending finished strands instead makes both sets turn translucent.
    let weights = vec2(reading.weight, 1.0 - reading.weight);
    let noise = 0.5 + (mix(b, a, reading.weight) - 0.5) * inverseSqrt(dot(weights, weights));
    if plunge {
        // A plunge folds foam into winding rafts with open water
        // between. Compare coverage with a rank on moving material,
        // keeping finer grains only while a pixel still resolves them.
        let u = reading.first + foam_renewal(cycle, 11.0);
        let v = reading.second + foam_renewal(other, 32.0);
        let swirl = mix(foam_noise(1.39*v), foam_noise(1.39*u), reading.weight) - 0.5;
        let eddy = swirl * inverseSqrt(dot(weights, weights));
        let threshold = 1.0 - exp(-0.74 * (stocks.y + 0.20 * stocks.z));
        let cells = dot(noise.xyz - 0.5, vec3(0.39, 0.57, 0.36 * fine.x)) + 0.65 * eddy;
        let rim = abs(noise.x + 0.41 * (noise.z - 0.5) * fine.x - 0.49);
        let edge = 1.0 - smoothstep(0.0, 0.068, rim);
        let rank = 4.65 * cells + 0.62 * fine.y * (noise.w - 0.5);
        let band = max(0.28, 1.4 * smoothstep(0.015, 0.12, footprint));
        let folded = gaussian_lower_tail((film_quantile(threshold) - rank) / band);
        let patches = folded * mix(0.32, 0.82, noise.z);
        let raft = patches + (1.0 - patches) * edge * threshold;
        // Bubbles rise in turbulent pockets. Concentrate the same
        // area-mean stock into a fraction of each cell, then use its
        // local optical depth. Keep the homogenised column at distance.
        let packed = clamp(0.15 + 3.4 * stocks.x, 0.11, 0.93);
        let small = (noise.zw - 0.5) * fine;
        let gather = 2.34 * (noise.y - 0.5) + 2.3 * (noise.x - 0.5) + 1.4 * eddy
            + dot(small, vec2(3.21, 1.80));
        let cloud = gaussian_lower_tail((film_quantile(packed) - gather) / (0.25 + 0.5 * band));
        let density = 0.24 + 0.76 * cloud / packed;
        let distant = smoothstep(0.033,0.17,footprint);
        let slope = 0.69 * small + 0.33 * (noise.xy - 0.5);
        return mix(vec4(raft, density, slope), vec4(threshold * 0.76, 1.0, 0.0, 0.0), distant);
    }
    // The white part of a rapid gathers on the high side of a wave.
    // Use turbulent air for the mean area of fresh rafts. The same
    // locally moving features define the gaps and the bubble cloud.
    let small = fine * (noise.zw - 0.5);
    let island = noise.y - 0.5;
    let rim = noise.x - 0.5;
    let small_edge = dot(small, vec2(0.39,0.17));
    let rank = 3.35*island + 3.43*rim + 3.6*small_edge;
    let blur = sqrt(0.049 + 0.49 * (1.-fine.x) + 2. * smoothstep(0.045,0.16,footprint));
    let turbulence = 1. - exp(-AIR_OPACITY * stocks.x);
    let area = cover * (0.11 + 0.33 * turbulence);
    let shifted = film_quantile(area) + roll;
    let cells = gaussian_lower_tail((shifted - rank) / blur);
    let pores = clamp(0.70 + dot(vec2(0.48, 0.44), small), 0., 1.);
    let threads = 1. - smoothstep(0.028,0.075,abs(rim + small_edge));
    let film = mix(cells * pores, 1., 0.59 * threads * sqrt(area));
    let packed = min(0.14 + 2.7 * stocks.x, 0.78);
    let cloud = gaussian_lower_tail((film_quantile(packed) - rank) / (0.28 + 0.4*blur));
    let density = 0.105 + 0.895 * cloud / packed;
    let slope = 0.86*small + 0.38*vec2(island,rim);
    let mean = vec4(area*0.8, 1., 0., 0.);
    return mix(vec4(film,density,slope), mean,smoothstep(0.052,0.17,footprint));
}
