// At a moving start every parcel has already spent some time behind the
// hull. Integrate the same bow, transom and shaft sources along the initial
// wet course. The ordinary transport grid owns the result from here on.
fn passing_hull(hull: FoamHull, course: vec4<f32>, point: vec2<f32>, spacing: f32) -> vec4<f32> {
    let relative = hull.velocity.xy - course.xy - 0.027 * foam_settings.time_wind.zw;
    let offset = point - hull.location_axis.xy;
    // Clip the integral to the same disc as hull_births.
    let radius = hull.extent_rate.x + 5.;
    let speed2 = max(1e-6, dot(relative, relative));
    let closest = -dot(offset, relative) / speed2;
    let miss = offset + closest * relative;
    let span2 = radius * radius - dot(miss, miss);
    if span2 <= 0. { return vec4(0.); }
    let half_span = sqrt(span2 / speed2);
    let start = max(0., closest - half_span);
    let stop = min(course.z, closest + half_span);
    if start >= stop { return vec4(0.); }
    let axis = hull.location_axis.zw;
    let side = vec2(-axis.y, axis.x);
    let bins = clamp(ceil((stop - start) * sqrt(speed2) / max(0.48, spacing)), 4., 36.);
    let dt = (stop - start) / bins;
    var sum = vec4(0.);
    for (var k = 0u; k < u32(bins); k++) {
        let age = start + (f32(k) + 0.5) * dt;
        let at = offset + relative * age;
        let local = vec2(dot(at, axis), dot(at, side));
        // Add 2 D t to the variance of the cell footprint. Hold the
        // diffusivity at a partially aerated value for the first estimate.
        let width = sqrt(spacing * spacing + 24. * 0.05 * age);
        var drift = vec2(0.);
        let jet = jet_births(hull, at, course.xy, width, &drift);
        let rates = jet + swept_births(hull, local, course.xy, course.xy, width, &drift);
        let weight = 1. - smoothstep(0.55 * course.z, course.z, age);
        sum += age_stocks(rates, age) * (dt * weight);
    }
    return sum;
}

// The wake has width. The centreline may stop before a causeway while the
// last propeller footprint reaches the water on the far side. Check from
// the nearest admitted centre to this cell, including the last metre.
fn wet_course(hull: FoamHull, course: vec4<f32>, point: vec2<f32>) -> bool {
    let v = hull.velocity.xy;
    let offset = point - hull.location_axis.xy;
    let age = clamp(-dot(offset, v) / max(1e-8, dot(v,v)), 0., course.z);
    let delta = offset + v * age;
    let stride = min(0.5, 0.5 * map.origin_spacing_margin.z);
    let steps = max(1., ceil(length(delta) / stride));
    if steps > 48. { return false; }
    for (var k = 0u; k < u32(steps); k++) {
        let wet = map_sample(point - delta * (f32(k) / steps));
        if wet.body != u32(course.w) || (wet.has_bed && wet.row.water.x <= wet.bed) {
            return false;
        }
    }
    return true;
}

@compute @workgroup_size(8, 8)
fn prime_wash(@builtin(global_invocation_id) id: vec3<u32>) {
    let level = id.z;
    let local = vec2<i32>(id.xy);
    if !foam_inside(local) { return; }
    let spacing = FOAM_SPACING[level];
    let point = (vec2<f32>(foam_settings.origins[2u + level].xy + local) + 0.5) * spacing;
    var sum = vec4(0.);
    for (var i = 0u; i < foam_settings.banks.z; i++) {
        let course = foam_settings.tracks[i];
        if course.z <= 0. { continue; }
        let hull = foam_settings.hulls[i];
        let value = passing_hull(hull, course, point, spacing);
        if any(value > vec4(0.)) && wet_course(hull, course, point) {
            sum += value;
        }
    }
    if !any(sum > vec4(0.)) { return; }
    // Foam can share a bank with an existing plunge. Leave room for it.
    let address = foam_index(foam_settings.banks.y, level, local);
    let old = foam_stocks.stocks[address];
    let cover = sum.y + sum.z;
    let film = sum.yz * ((1. - exp(-cover)) / max(cover, 1e-6));
    let room = max(0., 1. - old.y - old.z);
    foam_stocks.stocks[address] = old + vec4(1. - old.x, room, room, 1. - old.w)
        * vec4(1. - exp(-sum.x), film, 1. - exp(-sum.w));
}
