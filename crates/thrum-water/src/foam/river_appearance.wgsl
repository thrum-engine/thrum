// The dark centre of a bubble transmits light. Its steeper sides
// reflect the sky. Rims stay inside each site's footprint.
fn river_window(at: vec2f, radius: f32, width: f32) -> vec4f {
    let t = length(at);
    let edge = min(0.06, 0.024 + 0.5 * width);
    let window = 1. - smoothstep(0.78 * radius - edge, 0.78 * radius + edge, t);
    let outer = 1. - smoothstep(radius - edge, radius + edge, t);
    return vec4(window, outer - window, at * (outer / radius));
}

fn river_cluster(p: vec2f, width: f32) -> vec4f {
    let cell = floor(p);
    var shape = vec3(0., 0., 1.);
    var gap = 1.;
    // Each of the four surrounding sites can move by 0.43 of a cell.
    // Even the largest rim then stops short of the next cell's edge.
    for (var i = 0u; i < 4u; i++) {
        let corner = vec2f(f32(i & 1u), f32(i >> 1u));
        let z = cell + corner;
        var seed = fract(z.xyx * vec3(0.1031, 0.1030, 0.0973));
        seed += dot(seed, seed.yzx + 33.33);
        let sample = fract((seed.xxy + seed.yzz) * seed.zyx);
        let at = fract(p) - corner - 0.86 * (sample.xy - 0.5);
        let radius = 0.08 + 0.39 * sample.z*sample.z;
        let edge = length(at) - radius;
        if edge < gap {
            shape = vec3(at, radius);
            gap = edge;
        }
    }
    if gap >= 0.06 { return vec4(0.); }
    return river_window(shape.xy, shape.z, width);
}

fn river_windows(p: vec2f, eddy: vec2f, width: f32) -> vec4f {
    // Two sizes centred on roughly 5 and 1.5 mm diameter. Thin
    // clusters open holes first. Both read the carried eddy field.
    let swirl = mat2x2(vec2(0.6,0.8),vec2(-0.8,0.6));
    let large = river_cluster(95. * (swirl * p) + vec2(0.65, 1.8)*eddy, width * 95.);
    let a = vec4(large.xy, transpose(swirl) * large.zw) * smoothstep(0.10, 0.38, eddy.y);
    if width >= 0.0025 { return a; }
    let rot = mat2x2(vec2(0.96,0.28),vec2(-0.28,0.96));
    let q = 298. * (rot * p) + vec2(1.7,-2.4)*eddy;
    let b = river_cluster(q, width * 298.) * (0.32 + 0.68 * smoothstep(0.11, 0.69, eddy.x));
    return a + vec4(b.xy, transpose(rot) * b.zw) * (1.-a.x-a.y)*(1.-smoothstep(0.0007,0.0025,width));
}

// Only the small convolution kernel rotates with the current. Rotating
// the whole coordinate would drag remote water through the bend.
fn river_foam_grain(point: vec2<f32>, direction: vec2<f32>, fine: vec2<f32>) -> vec4<f32> {
    let cluster_field = foam_noise(point * 3.5 + vec2(19.7,5.3));
    let grain = point * 11.6 + vec2(1.18,-0.83)*cluster_field;
    let along = direction * 0.87;
    let points = array(grain - along, grain, grain + along);
    var taps: vec3f;
    for (var i = 0u; i < 3u; i++) {
        taps[i] = foam_noise(points[i]);
    }
    let thread = 0.27 * taps.x + 0.46 * taps.y + 0.27 * taps.z;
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

fn river_foam_cover(stocks: vec4<f32>, hit: vec3f, current: vec2<f32>, track: vec4<f32>, footprint: f32, plunge: bool, roll: f32,
        carriage: vec4f, exposure: f32) -> vec4<f32> {
    let point = hit.xz;
    let cover = clamp(stocks.y + 0.16 * stocks.z, 0.0, 1.0);
    if cover < 0.0001 { return vec4(0.0, 1.0, 0.0, 0.0); }

    // Phase is continuous across the chart but varies from one part of a
    // trail to another. A reading changes its seed only at zero weight.
    var span = carriage.y;
    var clock = vec2(carriage.x, carriage.z);
    if track.w < 0.0 {
        // Keep the distance a lace reading covers in a sheared current
        // within the chart's bound on spatial deformation.
        span = min(span, track.z);
        let cycles = carriage.w / span;
        clock = vec2(fract(cycles), floor(cycles) % 256.0);
    }
    let phase = clock.x + 2.0 * foam_noise(point * 0.23 + vec2(27.0, 45.0));
    let reading = carried_points(point, current, vec2(phase, span));
    let cycle = u32(clock.y + floor(phase));
    let other = cycle + u32(fract(phase) >= 0.5);
    let direction = current / max(0.05, length(current));
    let fine = 1.0-smoothstep(vec2(0.009,0.003),vec2(0.044,0.014),vec2(footprint));
    let u = reading.first + foam_renewal(cycle, 11.0);
    let v = reading.second + foam_renewal(other, 32.0);
    var readings: array<vec4f, 2>;
    for (var second = 0u; second < 2u; second++) {
        readings[second] = river_foam_grain(select(u, v, second == 1u), direction, fine);
    }
    let a = readings[0];
    let b = readings[1];
    let grain = mix(b, a, reading.weight);
    // Renew the noise before taking the thread and opening contours.
    // Blending finished strands instead makes both sets turn translucent.
    let weights = vec2(reading.weight, 1.0 - reading.weight);
    let noise = 0.5 + (grain - 0.5) * inverseSqrt(dot(weights, weights));
    if plunge {
        // A plunge folds foam into winding rafts with open water
        // between. Compare coverage with a rank on moving material,
        // keeping finer grains only while a pixel still resolves them.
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
        // A dilute column has lost the dense white cores of its
        // pockets. Let their contrast fall with optical thickness,
        // keeping the same amount of air across the whole cell.
        let contrast = 0.76 * (1.0 - exp(-AIR_OPACITY * stocks.x));
        let density = 1.0 + contrast * (cloud / packed - 1.0);
        let distant = smoothstep(0.033,0.17,footprint);
        let slope = 0.69 * small + 0.33 * (noise.xy - 0.5);
        return mix(vec4(raft, density, slope), vec4(threshold * 0.76, 1.0, 0.0, 0.0), distant);
    }
    // The white part of a rapid gathers on the high side of a wave.
    // Use turbulent air for the mean area of fresh rafts. The same
    // locally moving features define the gaps and the bubble cloud.
    // The projected motion past the bubbles over a shutter interval
    // removes contrast first at the scale of individual bubbles.
    let movement = exposure * length(current);
    let sweep_width = movement / max(0.01, distance(hit,view.camera_xyz_time.xyz));
    let crossing = smoothstep(0.04, 0.32, sweep_width);
    let travel = (0.25 + 0.5*crossing)*movement;
    let sweep = vec4(3.5, 11.6, 38., 121.) * travel;
    let retained = inverseSqrt(1. + 0.54 * sweep*sweep);
    let small = fine * (noise.zw - 0.5) * retained.zw;
    let island = (noise.y - 0.5) * (1. - 0.70*crossing);
    let rim = (noise.x - 0.5) * (1. - 0.68*crossing);
    let small_edge = dot(small, vec2(0.52,0.44));
    let rank = 2.78*island*retained.x + 3.54*rim*retained.y + 4.1*small_edge;
    let bubble = 1. - smoothstep(0.0015,0.0044,footprint);
    var relief = vec4(0.);
    if bubble>0. {
        var panes: array<vec4f, 2>;
        for (var i = 0u; i < 2u; i++) {
            panes[i] = river_windows(select(u, v, i == 1u), readings[i].xy, footprint);
        }
        relief = mix(panes[1], panes[0], reading.weight) * (bubble * sqrt(retained.y));
    }
    let blur = sqrt(0.0625 + 0.35*(1.-bubble) + 0.48*(1.-fine.x) +
        0.31*(1.-retained.w) + 0.47*crossing + 2. * smoothstep(0.045,0.16,footprint));
    let turbulence = 1. - exp(-AIR_OPACITY * stocks.x);
    let area = cover * (0.11 + 0.33 * turbulence);
    let shifted = film_quantile(area) + (1.-0.45*crossing)*roll;
    let cells = gaussian_lower_tail((shifted - rank) / blur);
    let pores = clamp(0.70 + dot(vec2(0.48, 0.44), small), 0., 1.);
    let threads = 1. - smoothstep(0.028,0.075,abs(rim + small_edge));
    let solid = mix(cells * pores, 1., 0.40 * threads * sqrt(area) * retained.y * (1. - 0.7*crossing));
    let film = mix(solid * (1. - 0.92*relief.x), 1., relief.y * sqrt(cells));
    let packed = min(0.14 + 2.7 * stocks.x, 0.78);
    let cloud = gaussian_lower_tail((film_quantile(packed) - rank) / (0.28 + 0.4*blur));
    let density = 1. + 0.895 * (cloud / packed - 1.) * (1. - 0.57 * crossing);
    let slope = 0.86*small + 0.38*vec2(island,rim) + relief.zw;
    let mean = vec4(area*0.8, 1., 0., 0.);
    return mix(vec4(film,density,slope), mean,smoothstep(0.052,0.17,footprint));
}
