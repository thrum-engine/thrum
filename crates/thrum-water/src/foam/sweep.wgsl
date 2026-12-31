// The return of the lower bow sheet, in hull coordinates. Integrate
// projected width over four strips on each half of the entry. Their
// positive flux is bounded by the straight sweep plus the integral of
// |yaw| (w |w'| + x). This keeps the drag allocation through a turn.
fn bow_return(hull: FoamHull, at: vec2<f32>, approach: vec2<f32>, air: vec2<f32>,
              spacing: f32) -> vec2<f32> {
    let size = hull.extent_rate.xy;
    let yaw = hull.section.w;
    let projected = 2. * size.y * max(0., approach.x) + size.x * abs(approach.y)
        + 0.5 * abs(yaw) * dot(size, size);
    let work = hull.extent_rate.z / (3. * max(0.01, projected));
    let through = max(0.1, abs(approach.x));
    let tau = sqrt(size.y / 9.81);
    let depth = max(BOW_STREAM, 0.12 * size.y);
    let dx = size.x * 0.25;
    // Unresolved impact width (13 cm) and the footprint of a cell.
    let filter2 = 0.13 * 0.13 + spacing * spacing / 6.;
    var total = 0.;
    var flow = vec2(0.);
    var shoulder = size.y;
    for (var i = 1u; i <= 4u; i++) {
        let f = f32(i) * 0.25;
        let outside = hull_section(hull, f).x;
        let arm = vec2((f - 0.125) * size.x, 0.5 * (shoulder + outside));
        let normal = vec2(shoulder - outside, dx);
        shoulder = outside;
        let direction = normalize(normal);
        for (var side = -1.; side <= 1.; side += 2.) {
            let flip = vec2(1., side);
            let u = approach * flip + side * yaw * vec2(arm.y, -arm.x);
            let flux = dot(normal, u);
            if flux <= 0. { continue; }
            let into = dot(u, direction);
            let head = into * bow_load(hull, length(u));
            // Mean lower arc of bow_sheet. sqrt(0.60) times the rms
            // vertical fraction of the rippling sheet is about 0.75.
            let lift = 0.75 * head;
            let velocity = direction * (into + sqrt(1. - 0.75 * 0.75) * head);
            let flight = 2. * lift / 9.81;
            let dt = min(flight, bow_breakup(velocity - air * flip, lift));
            let displacement = (velocity - u) * dt;
            // Estimate steady entrainment at re-entry or breakup.
            // Detached spray can travel further. Broaden the footprint
            // with the throw, keeping its integral one on either grid.
            let gap = at * flip - (arm + displacement);
            let width = vec2(dx, normal.x) * 0.55 + 0.20 * abs(displacement);
            let inv = 1. / (width * width + vec2(filter2));
            let density = sqrt(inv.x * inv.y) * exp(-dot(gap * gap, inv)) / 3.14159265;
            let intact = dt / max(flight, 0.001);
            let energy = 500. * BOW_STREAM * lift * lift * sqrt(intact);
            total += density * flux * min(work, energy);

            // Mix the returning lateral momentum into the passing
            // surface layer. It deepens by its own depth in one gravity
            // time. The material itself continues on the transport grid.
            let aft = max(0., -gap.x);
            let age = aft / through;
            let mixing = tau / (tau + age);
            let run = velocity.y * age * min(0.33, BOW_STREAM / depth) * mixing;
            let spread = width.y + 0.1 * aft;
            let along = smoothstep(-width.x, width.x, -gap.x);
            let k = gap.y - run;
            let area = spread * spread + filter2;
            let section = along * exp(-k * k / area) * inverseSqrt(3.14159265 * area);
            let volume = BOW_STREAM * flux * section;
            flow += vec2(side * velocity.y, 1.) * (volume * mixing / depth);
        }
    }
    let near = 1. - smoothstep(3.5, 5., length(at) - size.x);
    return vec2(total / HULL_FILM_WORK, near * flow.x / (through + flow.y));
}

// Bow and stern rates (x, y) spend separate fractions of hull drag.
// z marks the shear slick. w is the share of the stern rate that
// reaches the surface immediately. Only the wave solver moves water.
fn hull_sweep(hull: FoamHull, at: vec2<f32>, current: vec2<f32>, ambient: vec2<f32>, spacing: f32,
              drift: ptr<function, vec2<f32>>) -> vec4<f32> {
    let axis = hull.location_axis.zw;
    let side = vec2(-axis.y, axis.x);
    let relative = hull.velocity.xy - current;
    let u = dot(relative, axis);
    let v = dot(relative, side);
    let extent = hull.extent_rate.xy;
    let half_beam = extent.y;
    let x = at.x / extent.x;
    let swept = hull.extent_rate.z / HULL_FILM_WORK; // m²/s at the wash conversion
    let filter2 = spacing * spacing / 6.;
    var velocity = vec2(0.);
    var rate = vec4(0.);
    let wind = foam_settings.time_wind.zw - current;
    let air = vec2(dot(wind, axis), dot(wind, side));
    let bow = bow_return(hull, at, vec2(u, v), air, spacing);
    rate.x = bow.x;
    velocity.y = bow.y;
    if abs(x) <= 1. {
        let shape = hull_section(hull, x);
        let reach2 = 0.4 * half_beam * half_beam + filter2;
        // Skin friction with Cf about 0.0035 over four half-lengths
        // times half-beam. Cap at 14% of reported drag and normalise
        // the two side profiles even where they overlap at the stem.
        let rel_sq = dot(relative, relative);
        let shear = 7. * rel_sq * sqrt(rel_sq) * extent.x * half_beam;
        let work = min(0.14 * hull.extent_rate.z, shear);
        let width2 = half_beam * half_beam + filter2;
        let slip = work * inverseSqrt(3.14159265 * width2) / (4. * extent.x * HULL_FILM_WORK);
        let yaw = hull.section.w;
        for (var sign_side = -1.; sign_side <= 1.; sign_side += 2.) {
            let n = vec2(shape.y, sign_side);
            let speed = vec2(u, v) + yaw * vec2(sign_side * shape.x, -at.x);
            let normal = dot(n, speed);
            let gap = at.y - sign_side * shape.x;
            rate.z += slip * exp(-gap * gap / width2);
            // Remove the normal approach at contact. Keep tangential
            // motion so the material travels down the hull to the stern.
            velocity += n * (normal / dot(n,n)) * exp(-gap * gap / reach2);
        }
    } else if x < -1. {
        // The two streams leaving the transom contract toward the
        // centre. Their cross-stream velocity follows the same curve.
        let aft = -at.x - extent.x;
        let run = 1.45 * half_beam;
        var transom = 0.81 * half_beam;
        var contraction = 0.39 / half_beam;
        if hull.section.x >= 0. {
            // The outgoing streams start at the last wetted corners
            // and continue the tangent of the two runs aft.
            transom = hull.section.x;
            contraction = -hull_section(hull, -1.).y / max(0.01, transom);
        }
        let separation = transom * exp(-contraction * aft);
        let width = 0.35 * half_beam + 0.20 * aft;
        let width2 = width * width + filter2;
        // Correct at the same midstep as the birth footprint. Both
        // arms spend what remains after the central stream has turned.
        let centre = hull.location_axis.xy - 0.5 * foam_settings.time_wind.x * hull.velocity.xy;
        let turn = transom_turn(hull, at, ambient, spacing, centre, foam_settings.camera.z);
        velocity += turn.xy;
        let advance = max(0., dot(hull.velocity.xy - ambient, axis));
        let head = turn.w * advance * advance / (2. * 9.81);
        // A thin layer falls into the depression. The two sides of the
        // run also bring inward momentum as the hull narrows aft.
        let fall = 2. * 9.81 * transom * head * min(BOW_STREAM, 0.5 * head);
        let taper = transom * contraction;
        let across2 = advance * advance * taper * taper / (1. + taper * taper);
        let convergence = (half_beam - transom) * BOW_STREAM * across2;
        let filling = 1000. * advance * (fall + convergence);
        let return_area = min(swept / 8., filling / HULL_FILM_WORK);
        rate.w = BOW_STREAM / (BOW_STREAM + head);
        rate.y += return_area * turn.z * turn.w;
        let source = (1. - turn.w) * (return_area * 0.5) * exp(-aft / run) / run * inverseSqrt(3.14159265 * width2);
        for (var sign_side = -1.; sign_side <= 1.; sign_side += 2.) {
            let gap = at.y - sign_side * separation;
            let kernel = exp(-gap * gap / width2);
            rate.y += source * kernel;
            let approach = u + hull.section.w * sign_side * transom;
            velocity.y -= sign_side * contraction * separation * kernel * approach;
        }
    }
    *drift += axis * velocity.x + side * velocity.y;
    return rate;
}
