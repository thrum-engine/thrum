fn pattern_patch(point: vec2<f32>, tile: vec2<f32>, footprint: f32) -> f32 {
    let angle = 6.2831853 * noise_hash(tile + 43.0);
    let sc = vec2(cos(angle), sin(angle));
    let local = point - tile * 3.2;
    let uv = vec2(dot(local, sc), dot(local, vec2(-sc.y, sc.x))) * 1.08
        + vec2(noise_hash(tile + 7.0), noise_hash(tile - 29.0));
    let mip = max(0.0, log2(max(1.0, 1.08 * footprint * f32(pattern_side()))));
    return pattern_value(uv, mip);
}
fn pattern_rank(point: vec2<f32>, footprint: f32) -> f32 {
    if pattern_side() <= 1u {
        // The procedural path has the same metre scale as the ranked
        // photograph. Ridges split into filaments and grains close to the eye.
        let coarse=foam_noise(point*2.7);
        let fine=1.0-smoothstep(0.018,0.15,footprint);
        let q=point*vec2(8.7,10.5)+vec2(1.2*coarse,0.37*coarse);
        let holes=foam_noise(q);
        var rank=mix(coarse,holes,0.43);
        if fine>0.0 {
            let fibre=abs(foam_noise(2.4*q+vec2(1.4*holes,3.8*coarse))-0.5);
            let broken=foam_noise(q*4.1+vec2(holes,coarse));
            rank+=fine*(0.70*(fibre-0.16)+0.34*(broken-0.5));
        }
        return clamp(0.5+(rank-0.5)*1.54,0.0,1.0);
    }
    let tile = floor(point / 3.2);
    let f = fract(point / 3.2);
    let w = smoothstep(vec2(0.30), vec2(0.70), f);
    let warp = vec2(foam_noise(point * 3.7), foam_noise(point * 4.9 + 23.0)) - 0.5;
    let warped = point + 0.19 * warp;
    return mix(
        mix(pattern_patch(warped, tile, footprint), pattern_patch(warped, tile + vec2(1.0, 0.0), footprint), w.x),
        mix(pattern_patch(warped, tile + vec2(0.0, 1.0), footprint), pattern_patch(warped, tile + 1.0, footprint), w.x),
        w.y);
}
fn ranked_cover(stocks: vec4<f32>, point: vec2<f32>, footprint: f32) -> f32 {
    let cover = clamp(stocks.y + stocks.z, 0.0, 1.0);
    if cover < 0.0001 { return 0.0; }
    let rank = pattern_rank(point, footprint);
    let varied = mix(0.72, 1.20, foam_noise(point * vec2(0.69, 1.27)));
    let lace = smoothstep(rank - 0.10, rank + 0.10, varied * (0.70 * cover + 0.49 * stocks.y));
    let wind = foam_settings.time_wind.zw;
    let speed = length(wind);
    let along = select(vec2(1.0, 0.0), wind / max(0.001, speed), speed > 0.001);
    let streak_coords = vec2(dot(point, along), dot(point, vec2(-along.y, along.x)));
    let streak = smoothstep(0.22, 0.72, foam_noise(streak_coords * vec2(0.78, 3.60)));
    let broken = mix(0.16 + 0.84 * streak, 1.0, smoothstep(0.04, 0.22, stocks.y));
    let feather = sqrt(cover) * min(1.0, 1.55 * lace + 0.22 * cover) * broken;
    // A cap's body is churned water, not a flat sheet: its density varies.
    let churned = mix(0.72, 1.0, foam_noise(point * vec2(1.9, 2.3) + 11.0));
    let core = smoothstep(0.30, 0.90, stocks.y);
    // Retain open breaks inside bright fresh film. Older film travels as
    // narrow bands inside the stock's elongated support.
    let cap_gaps = mix(0.19, 1.0, smoothstep(0.30, 0.65,
        foam_noise(point * vec2(0.93, 1.46) + 7.0)));
    let fresh_share = clamp(stocks.y / max(cover, 0.002), 0.0, 1.0);
    let strip = mix(0.09 + 0.91 * streak, cap_gaps, fresh_share);
    let density = mix(1.0, strip, water.crest_now.anchor_gain.w);
    // A dense cap still transmits through the clear areas between bubbles.
    // Rank is advected by the same two clocks as the edge of the film.
    let windows=1.0-smoothstep(0.018,0.31,footprint);
    let holes=smoothstep(0.41,0.88,rank + 0.05*(1.0-fresh_share));
    let pockets=1.0-windows*(0.09+0.63*holes);
    let near = density * max(feather, core) * mix(1.0, churned, smoothstep(0.35, 0.85, cover))*pockets;
    let filtered = mix(density, 1.0, smoothstep(1.0, 5.0, footprint)) * max(cover, core) *
        mix(mix(1.0, churned, smoothstep(0.35, 0.85, cover)), 1.0,
        smoothstep(0.5, 4.0, footprint));
    return mix(near, filtered, smoothstep(0.16, 1.0, footprint)) * smoothstep(0.008, 0.028, cover);
}

// The film rides on a current in two readings, the outgoing one renewed
// while it has no weight. Still water has one.
fn carried_lace(stocks: vec4<f32>, point: vec2<f32>, current: vec2<f32>, footprint: f32) -> f32 {
    let carried = any(current != vec2(0.0));
    var reading = Carriage(point, point, 0.0);
    if carried { reading = carried_points(point, current, water.carriage.xy); }
    let cycle = u32(water.carriage.z);
    let renewal = 1.4 * smoothstep(0.0, 0.8, length(current));
    var lace = 0.0;
    for (var second = 0u; second < select(1u, 2u, carried); second++) {
        var at = reading.first;
        if carried && second == 0u {
            at += renewal * foam_renewal(cycle, 11.0);
        } else if carried {
            at = reading.second + renewal * foam_renewal(cycle + u32(water.carriage.x >= 0.5), 32.0);
        }
        lace = mix(ranked_cover(stocks, at, footprint), lace, select(0.0, reading.weight, second == 1u));
    }
    return lace;
}

fn fresh_share(s:vec4<f32>)->f32 {
    return s.y/max(0.0001,s.y+s.z);
}
fn opposing_foam(p:vec3<f32>,level:f32)->vec3<f32> {
    let support=1.-smoothstep(0.07,0.87,p.y-level);
    if support<=0. {return vec3(0.);}
    let s=foam_at(p.xz,0.027*foam_settings.time_wind.zw);
    return vec3(support*clamp(vec2(s.x,s.y+s.z),vec2(0.),vec2(1.)),fresh_share(s));
}

// Outside the transported windows the open-sea estimate also
// includes equilibrium shore stocks. The last lane locates their
// fresh front. Avoid evaluating the distant bed at a nearby pixel.
fn distant_foam(point:vec3f, row:SurfaceRow, dx:vec2f, dy:vec2f, jacobian:f32,
        offshore:f32, footprint:f32, support:f32)->vec4f {
    let shape = water.crest_now;
    var front = 0.;
    let variance = max(0.001, dot(row.gains * row.gains, foam_settings.jacobian_variance)
        + support * (support * shape.crown.z + row.gains.x * shape.crown.w));
    let wind_velocity = foam_settings.time_wind.zw;
    let speed = length(wind_velocity);
    let wind = smoothstep(5.0, 18.0, speed);
    let heading = wind_velocity / max(speed, 0.001);
    // The near field gets its shape from the transported stocks. Offshore,
    // integrate the broad wind-sea crest across the part of a pixel that
    // crosses the crest. A long footprint along the ridge does not average
    // across a whole wave. Beyond one wind wavelength retain the mean only.
    let cross_crest = abs(dot(dx, heading)) + abs(dot(dy, heading));
    let crest_filter = smoothstep(6.0, 44.0, cross_crest);
    let phase = mix(jacobian, 1.0, max(crest_filter, smoothstep(32.0, 96.0, footprint)));
    var caps = wind * gaussian_lower_tail((0.82 - phase) / sqrt(variance));
    let resolved_groups = smoothstep(240.0, 480.0, offshore) *
        (1.0 - smoothstep(28.0, 120.0, footprint));
    if resolved_groups > 0.0 && wind > 0.0 {
        // Unresolved caps concentrate into travelling groups until the
        // footprint covers a whole group. Symmetric rank weights have
        // unit mean, so the held age-stock match still drives the haze.
        let advected = point.xz - 0.23 * wind_velocity * water.carriage.w;
        let axis = vec2(-heading.y, heading.x);
        let chart = vec2(dot(advected, heading) / 36.0, dot(advected, axis) / 64.0);
        let bent = chart + 0.28 * vec2(sin(chart.y * 2.31), cos(chart.x * 1.87));
        let occupancy = 2.0 * smoothstep(0.38, 0.62, foam_noise(bent));
        caps *= mix(1.0, occupancy, resolved_groups);
    }
    let shore = 1.0 - exp(-1.65 * row.loss);
    // Past the coarse level the caps continue with the mean the level held,
    // placed on crests by the estimator divided by its own expected mean.
    // The pixel's Jacobian and the unresolved spread each carry about the
    // spectrum's variance, so the estimator's mean is taken at twice it.
    let expected = wind * gaussian_lower_tail(-0.18 / sqrt(2.0 * variance));
    let held = foam_held();
    let placed = min(vec3(1.0), held.xyz * (caps / max(expected, 0.0001)));
    let sea = mix(vec3(0.04, 0.08, 0.10) * caps, placed, held.w);
    var far = vec3(sea.xy, sea.z + 0.34 * shore);
    if SURF_CACHE_ENABLED && row.loss > 0.0 {
        // Continue the distributed shore source beyond the moving windows.
        // At equilibrium the film spends 6 s fresh and 13 s aged.
        let bed = map_cell(point.xz);
        let birth = select(0.0, row.loss * 0.39, bed.inside && point.y > bed.bed);
        let air_birth = 0.22 * birth;
        let air = air_birth / (air_birth + 1.0 / 2.4);
        let film = clamp((birth + 0.60 * air / 2.4) / (birth + 1.0 / 19.0), 0.0, 1.0);
        // A mapped bed can end while swell is still losing power there.
        // Feather that estimate into open-sea cover before the bed ends.
        let grid = vec2<f32>(bed.corners[0]) + bed.uv;
        let edge = min(grid, vec2<f32>(map.size_count_sea.xy - 1u) - grid);
        let fade = smoothstep(vec2(0.0), vec2(12.0), edge);
        let shore_support = fade.x * fade.y;
        // Low diffuse cover leaves water visible between distant fronts.
        // Only the phase-resolved face draws the extra fresh film.
        let fresh = film * (6.0 / 19.0);
        let aged = film * (13.0 / 19.0);
        let diffuse_cover = 0.07;
        let shore_stocks = shore_support * vec3(0.35 * air, diffuse_cover * vec2(fresh, aged));
        front = shore_support * (1.0 - sea.y) * fresh * (0.42 - diffuse_cover);
        far = sea + (vec3(1.0) - sea) * shore_stocks;
    }
    return vec4(far,front);
}

fn foam_surface(point: vec3<f32>, rest: vec2<f32>, material:vec4<f32>, row: SurfaceRow, dx: vec2<f32>, dy: vec2<f32>, jacobian: f32,
    face: f32, incline: f32, folded: bool, distant: f32, grain:ptr<function,vec4<f32>>, plume:ptr<function,vec2<f32>>) -> vec4<f32> {
    let footprint = max(length(dx), length(dy));
    let shape = water.crest_now;
    let support = select(crest_weight(rest, row.level - row.bed, row.gains.x, shape), 0.0, SURF_CACHE_ENABLED);
    let offshore = length(point.xz - view.camera_xyz_time.xz);
    let drift = row.current + 0.027 * foam_settings.time_wind.zw;
    let registered = shape.anchor_gain.w * support * (1.0 - smoothstep(30.0, 100.0, offshore))
        * (1.0 - smoothstep(0.33, 0.83, jacobian));
    var sample = foam_pair(mix(point.xz, rest, registered), drift);
    var distant_front = 0.;
    if sample.distant_weight > 0. {
        let far = distant_foam(point,row,dx,dy,jacobian,offshore,footprint,support);
        sample.stocks += sample.distant_weight * vec4(far.xyz,0.);
        distant_front = far.w;
    }
    sample.stocks = presented_foam(sample.stocks);
    var stocks = sample.stocks;
    let open_gale = shape.anchor_gain.w * support * (1.0 - sample.distant_weight)
        * (1.0 - smoothstep(0.0, 0.002, stocks.w));
    let fresh_front = stocks.y + sample.distant_weight * distant_front;
    // Dense shallow-water foam still leaves gaps between groups of bubbles.
    // Weight the coarse breakup by depth-limited power so offshore caps
    // and the hull's own film keep their contact profile.
    let shore_mix = select(smoothstep(0.16, 0.95, row.loss),
        smoothstep(0.015, 0.12, row.loss), SURF_CACHE_ENABLED);
    let sheets=PLUNGING_SURF && pattern_side()<=1u && all(row.current==vec2(0.));
    if shore_mix > 0.0 && !sheets {
        let holes = foam_noise(point.xz * vec2(0.65, 1.18));
        let porous = mix(0.23, 0.83, smoothstep(0.24, 0.78, holes));
        let shallow = mix(1.0, porous, shore_mix);
        // Aged wash opens first. Fresh film at the breaker still bleaches
        // the face before it spreads into the receding sheet.
        let cover = stocks.yz * select(vec2(shallow), vec2(mix(1.0, porous, 0.55 * shore_mix),
            shallow * mix(1.0, 0.55, shore_mix)), SURF_CACHE_ENABLED);
        stocks = vec4(stocks.x, cover, stocks.w);
    }
    // Extinction and the angular response use one column amount.
    // Openings in the surface film leave submerged bubbles in place.
    var air = clamp(stocks.x, 0., 1.);
    var wake = 0.;
    var wet = 0.;
    if !SURF_CACHE_ENABLED && row.track.w == 0. {
        wet = smoothstep(0.002, 0.021, sample.stocks.w);
        if wet > 0. {
            let flow = row.current + wake_velocity(point.xz, 0.);
            let carried = wake_reading(sample.stocks, point.xz, flow, row.current, footprint);
            *plume = wake_plume(air, carried, footprint, wet);
            wake = wake_lace(carried, sample.stocks, footprint, grain);
            if wet == 1. {
                return vec4(air, wake, fresh_share(sample.stocks), stocks.w);
            }
            *grain *= wet;
        }
    }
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
