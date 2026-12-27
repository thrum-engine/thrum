
// For a hull's trail one coarse footprint can cover both the churn
// and the clear water beside it. Generating the whole wake again at
// that scale saturates a much larger area. Where the complete square
// is available, start this step with its area average. Read only the
// accepted bank so all workgroups see the same instant.
fn foam_source(level: u32, at: vec2<i32>) -> vec4<f32> {
    let bank = foam_settings.banks.x;
    let stock = foam_load(bank, level, at);
    if level == 0u || stock.w <= 0.00001 { return stock; }
    const ratio = i32(FOAM_SPACING[1] / FOAM_SPACING[0]);
    let first = (foam_settings.origins[1].xy + at) * ratio - foam_settings.origins[0].xy;
    // Leave room for the widest fine transport stencil on every side.
    if any(first < vec2(3)) || any(first + ratio + 3 > vec2(i32(foam_settings.window.x))) {
        return stock;
    }
    var sum = vec4(0.);
    for (var j = 0; j < ratio; j++) {
        for (var i = 0; i < ratio; i++) {
            sum += foam_stocks.stocks[foam_index(bank, 0u, first + vec2(i, j))];
        }
    }
    return sum / f32(ratio * ratio);
}

@compute @workgroup_size(8, 8)
fn prepare_transport(@builtin(global_invocation_id) id: vec3<u32>) {
    let level = id.z;
    let local = vec2<i32>(id.xy);
    if !foam_inside(local) { return; }
    let spacing = FOAM_SPACING[level];
    let old = foam_settings.origins[level].xy;
    let point = (vec2<f32>(old + local) + 0.5) * spacing;
    let dt = foam_settings.time_wind.x;
    let row = map_sample(point);
    var stocks = max(vec4(0.0), age_stocks(foam_source(level, local), dt));
    var movement = vec4(0.0);
    if row.body != NO_BODY {
        let depth = select(1e30, row.row.water.x - row.bed, row.has_bed);
        let gain = limit_gains(row.row.gains, depth, water.heights, map.swash.x, map.origin_spacing_margin.w);
        let dt_column = foam_settings.camera.z;
        let wake = wake_at(point, dt_column);
        // A resolved shore cell already owns both the wet test
        // and the drift. The plain column is needed only off that grid.
        let state=shore_state(level,local);
        var column: Wave;
        if row.has_bed && state==0u {
            let current = row.row.water.yz;
            let track = map_wave_track(point, row.body, current);
            column = foam_column(point, gain, dt_column, current, track);
        }
        if select(state==2u,depth + column.displacement.y + wake.x > 0.0,state==0u) {
            let wave = foam_wave(point, gain, spacing);
            let energy_before = row.row.gains * water.heights;
            let loss = lost_wave_power(row.row.gains, gain, water.heights);
            let d = wave.differential;
            let compression = d.x * d.z - d.y * d.y;
            let wind = foam_settings.time_wind.zw;
            let relative_height = wave.height / max(water.scatter.w, 0.001);
            let crest = smoothstep(-0.08, 0.30, relative_height);
            var ridge_birth = 1.0;
            // Only the most compressed crests break, and they whiten fast, so a
            // gale holds bright caps on open water: about 15% steady cover in
            // the fine level, near the whitecap fractions measured at sea.
            // Advect with the same orbital velocity that changes the
            // encounter. hull_births adds only the local sweep and jet.
            let orbital = wake_velocity(point, dt_column);
            var eddy = vec3(0.);
            if level == 0u { eddy = wake_mixing(point, stocks, row.row.water.yz); }
            var wash = orbital + eddy.xy;
            let hull = hull_births(point, row.row.water.yz, orbital, spacing, &wash);
            var breaking = 1. - smoothstep(0.26, 0.54, compression);
            let shape = water.crest_now;
            if shape.anchor_gain.w > 0.0 {
                let support = crest_weight(point, depth, gain.x, shape) * (1.0 - hull.z);
                let displaced = point + wave.horizontal;
                // Sample both sides of the swept ridge footprint before
                // averaging the nonlinear source. Keep the broad crest and
                // neighbouring trough separate even at the coarse level.
                let sweep = 0.5 * dt * 0.32 * wind;
                let front = compression * crest_map_jacobian(displaced + sweep, shape, support);
                let rear = compression * crest_map_jacobian(displaced - sweep, shape, support);
                let swept = 1. - 0.5 * (smoothstep(0.27, 0.64, front) + smoothstep(0.27, 0.64, rear));
                breaking = mix(breaking, swept, shape.anchor_gain.w);
                // The front of a moving crest sheds foam where the
                // horizontal map is still converging toward the ridge.
                let front_weight = smoothstep(-0.02, 0.05, rear - front);
                let lip = smoothstep(0.58, 1.20, relative_height) * mix(0.62, 1.45, front_weight);
                let exposed = support * shape.anchor_gain.w * (1.0 - smoothstep(0.01, 0.07, stocks.w));
                ridge_birth = mix(1.0, lip, exposed);
                // The bright lip foams briefly before the whitewater becomes
                // the older film carried downwind by the transport kernel.
                var shed_rate = 0.88;
                var retained = 1.0;
                if (foam_settings.hold.z > 0.0) && level == 0u && exposed > 0.0 {
                    // Behind the breaking ridge the loose film drains, leaving
                    // wind-aligned ribbons. Shape the transfer here so an
                    // existing ribbon keeps its form through a wind edit.
                    let heading = wind / max(1.0, length(wind));
                    let along = dot(point, heading);
                    let across = dot(point, vec2(-heading.y, heading.x));
                    let ribbon = foam_noise(vec2(0.10 * along, 1.35 * across));
                    retained = mix(0.10, 1.0, smoothstep(0.43, 0.73, ribbon));
                    shed_rate += 2.4 * (1.0 - breaking);
                }
                let shed = stocks.y * (1.0 - exp(-shed_rate * dt * exposed));
                stocks.y -= shed;
                stocks.z += retained * shed;
            }
            let whitecap = pow(smoothstep(5.0, 18.0, length(wind)), 1.30) * crest * 3.2 * breaking * ridge_birth;
            let wake_break = 0.6 * max(0.0, length(wake.yz) - 0.46) *
                (1.0 - hull.z) * smoothstep(0.08, 0.30, abs(wake.w));
            let shore = shore_rates(level, local, loss * 0.39);
            let rates = vec4(0.55 * whitecap + wake_break + shore.y,
                whitecap + wake_break + shore.x, 0.0, 0.0) + vec4(hull.xy, 0.0, hull.w);
