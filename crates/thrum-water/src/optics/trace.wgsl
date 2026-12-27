// A scene ray can see through the part of a registered body that fades.
fn registered_source(hit: GatherHit) -> bool {
    if !hit.registered || !FALL_OPTICS || optics.shaft_extent.z == 0u { return hit.registered; }
    let count = u32(optics.reach_slope_scene.w);
    for (var index = 0u; index < count; index++) {
        let source = optics.sources[index];
        if all(hit.pixel >= source.xy) && all(hit.pixel < source.zw)
            && in_box(hit.point, optics.bodies[index])
            && (!FALL_OPTICS || source_matches(hit, optics.bodies[index])) {
            return true;
        }
    }
    return false;
}

fn trace_source(
    hit: GatherHit, origin: vec3<f32>, body: OpticsBody, registered: bool, side: f32,
) -> bool {
    if registered {
        return in_box(hit.point, body) && (side == 0.0 || side * (hit.point.y - origin.y) > 0.0);
    }
    if side > 0.0 { return hit.point.y > origin.y && !registered_source(hit); }
    if side < 0.0 { return hit.point.y < origin.y - 0.01 && !registered_source(hit); }
    return hit.point.y > origin.y - 0.04 && !registered_source(hit);
}

// The opaque depth at a hit must be near the ray itself. A foreground
// occluder that was already in front of the ray does not create a crossing.
fn trace(
    origin: vec3<f32>, ray: vec3<f32>, interval: vec2<f32>,
    body: OpticsBody, registered: bool, offset: vec2<f32>, side: f32,
) -> GatherHit {
    if interval.x >= interval.y { return empty_hit(); }
    // On Preset::Low, skip the 4x offset retry rays around hidden banks in `trace_scene`.
    if optics.trace_budget.x <= 16u && !registered && any(offset != vec2(0.0)) {
        return empty_hit();
    }
    // The scene's silhouettes need finer brackets over the full reach.
    // Registered geometry already restricts the trace to its short interval.
    let air_body = registered && side > 0.0;
    let low_scene = !registered && optics.trace_budget.x <= 16u;
    let scene_steps = select(optics.trace_budget.x, min(optics.trace_budget.x, 10u), optics.trace_budget.x <= 16u);
    let steps = select(scene_steps, select(16u, 32u, air_body), registered);
    let step = (interval.y - interval.x) / f32(steps);
    var previous = interval.x;
    var clear = false;
    var near_texel = empty_hit();
    var near_error = 1.0;
    var low_occ_delta = 1e9;
    for (var i = 0u; i <= steps; i++) {
        // An air ray can enter a hull just above the interface. Concentrate
        // its samples at box entry before its projection passes the waterline.
        let f = f32(i) / f32(steps);
        let low_phase = (exp2(4.0 * f) - 1.0) / 15.0;
        let phase = select(select(select(f * f, low_phase, low_scene), f, registered), f * f * f, air_body);
        let t = mix(interval.x, interval.y, phase);
        let p = origin + ray * t;
        let projected = optics_project(p);
        if projected.z < 0.0 { return near_texel; }
        let uv = projected.xy + offset;
        // Underwater traces and primary scene reflections begin at the visible
        // surface fragment with zero screen offset. While clip w stays positive,
        // the projection is monotone on both axes and cannot re-enter the view.
        if (side != 0.0 || (!registered && all(offset == vec2(0.0))))
            && (any(uv < vec2(0.0)) || any(uv >= vec2(1.0)))
        {
            return near_texel;
        }
        var hit = gather_probe(uv);
        let delta = length(p - view.camera_xyz_time.xyz) - hit.distance;
        // A ray in front of opaque depth has not reached a candidate.
        // Only a hull rising through the surface also checks the nearest
        // air-side texel. Delay reconstruction and source lookup until then.
        if hit.distance == 0.0 || (delta < 0.0 && !air_body) {
            previous = t;
            clear = true;
            continue;
        }
        hit.point = gather_point(hit.pixel, hit.distance);
        let scene = !registered && side == 0.0;
        if scene && registered_source(hit) {
            previous = t;
            clear = true;
            continue;
        }
        var eligible = hit.point.y > origin.y - 0.04;
        if !scene { eligible = trace_source(hit, origin, body, registered, side); }
        if low_scene && eligible && delta >= 0.0 {
            let occ_along = dot(hit.point - origin, ray);
            if occ_along > 0.02 && occ_along <= interval.y && delta < low_occ_delta {
                near_texel = hit;
                near_texel.edge = 1.0;
                low_occ_delta = delta;
            }
        }
        if air_body && eligible {
            // At the waterline a subpixel run of air-side depth may end
            // between march samples. Accept the nearest depth texel only
            // when its reconstructed point is within one texel of the ray.
            let offset_from_origin = hit.point - origin;
            let along = dot(offset_from_origin, ray);
            let footprint = hit.distance * 2.0 * max(
                view_aux.viewport_inv_viewport.z, view_aux.viewport_inv_viewport.w,
            );
            let error = length(offset_from_origin - along * ray) / footprint;
            if along > 0.0 && along <= interval.y && error < near_error {
                near_texel = hit;
                near_texel.edge *= 1.0 - smoothstep(0.5, 1.0, error);
                near_error = error;
            }
        }
        // At the waterline the first depth sample behind the ray can have
        // crossed into the submerged part of the same hull. Keep that depth
        // bracket, then require the resolved source to be on the air side.
        let brackets = eligible || (air_body && in_box(hit.point, body));
        let projected_step = max(step, t - previous);
        if delta >= 0.0 && brackets && (clear || delta < 0.75 * projected_step + 0.04) {
            var left = previous;
            var right = t;
            var best = hit;
            let refine = select(select(7u, 5u, registered && side == 0.0), 5u, optics.trace_budget.x <= 16u);
            for (var j = 0u; j < refine; j++) {
                let middle = 0.5 * (left + right);
                let q = origin + ray * middle;
                let candidate = gather_at(optics_project(q).xy + offset);
                if candidate.distance > 0.0 && length(q - view.camera_xyz_time.xyz) >= candidate.distance
                    && ((registered && (side == 0.0 || in_box(candidate.point, body)))
                        || (!registered && trace_source(candidate, origin, body, false, side))) {
                    right = middle;
                    best = candidate;
                } else {
                    left = middle;
                }
            }
            if air_body && !trace_source(best, origin, body, true, side) {
                best = gather_at(optics_project(origin + ray * left).xy);
                if best.distance == 0.0 || !trace_source(best, origin, body, true, side) {
                    previous = t;
                    clear = false;
                    continue;
                }
            }
            let along = dot(best.point - origin, ray);
            let error = length(best.point - origin - along * ray);
            let tolerance = select(0.018, 0.045, registered)
                + best.distance * select(1.8, 3.0, registered) * max(
                view_aux.viewport_inv_viewport.z, view_aux.viewport_inv_viewport.w,
            );
            let minimum = select(0.02, 0.0, registered && side > 0.0);
            if along > minimum && along <= interval.y + 0.03 && error < 2.0 * tolerance
                && (!registered || in_box(best.point, body)) {
                let agreement = 1.0 - smoothstep(0.75 * tolerance, 2.0 * tolerance, error);
                if low_scene && agreement < 0.85 {
                    if delta < low_occ_delta {
                        near_texel = best;
                        near_texel.edge = 1.0;
                        low_occ_delta = delta;
                    }
                } else {
                    if registered || side != 0.0 {
                        // Underwater paths use this weight directly. Keep the
                        // gather's viewport fade as the refracted ray leaves it.
                        best.edge *= agreement;
                    } else {
                        best.edge = select(agreement, 1.0, low_scene);
                    }
                    return best;
                }
            }
        }
        clear = delta < 0.0;
        previous = t;
    }
    return near_texel;
}

fn trace_bodies(origin: vec3<f32>, ray: vec3<f32>, reach: f32, mask: u32, side: f32) -> GatherHit {
    var remaining = mask & GATHER_BODY_MASK;
    var closest = reach;
    var best = empty_hit();
    while remaining != 0u {
        let index = firstTrailingBit(remaining);
        remaining &= remaining - 1u;
        if optics.sources[index].z == 0u { continue; }
        let body = optics.bodies[index];
        let start = select(0.015, 0.0, side > 0.0);
        let interval = box_interval(origin, ray, body, vec2(start, closest));
        var hit = empty_hit();
        if FALL_OPTICS && body.low.w > 0.0 {
            if side != 0.0 || ray.y <= 0.0 { continue; }
            hit = reflected_fall(origin, ray, interval, body);
        } else {
            hit = trace(origin, ray, interval, body, true, vec2(0.0), side);
        }
        if hit.distance > 0.0 {
            closest = dot(hit.point - origin, ray);
            best = hit;
        }
    }
    return best;
}
