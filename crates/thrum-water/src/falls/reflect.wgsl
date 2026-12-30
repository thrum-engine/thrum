// A scene ray can see through the part of a registered body that fades.
fn registered_source(hit: GatherHit) -> bool {
    if !hit.registered || optics.shaft_extent.z == 0u { return hit.registered; }
    let count = u32(optics.reach_slope_scene.w);
    for (var index = 0u; index < count; index++) {
        let source = optics.sources[index];
        if all(hit.pixel >= source.xy) && all(hit.pixel < source.zw)
            && in_box(hit.point, optics.bodies[index])
            && source_matches(hit, optics.bodies[index]) {
            return true;
        }
    }
    return false;
}

fn source_matches(hit: GatherHit, body: OpticsBody) -> bool {
    return body.low.w == 0.0 || fall_coverage(hit) > 0.018;
}

// A fall occupies a thin sheet in its box. Project its gathered depth
// back onto the water ray. Start near the bottom of the sheet and try
// further samples when a hole in the film or a foreground object intervenes.
// A box entry is never itself a colour. Only visible tagged depth inside
// the box and the reflection footprint can supply light.
fn reflected_fall(origin: vec3f, ray: vec3f, interval: vec2f, body: OpticsBody) -> GatherHit {
    let lo = max(interval.x, 0.045 / ray.y);
    if lo >= interval.y { return empty_hit(); }
    let camera = view.camera_xyz_time.xyz;
    let seeds = array(0.10, 0.36, 0.64, 0.89);
    var best = empty_hit();
    for (var i = 0u; i < 4u; i++) {
        var t = mix(lo, interval.y, seeds[i]);
        for (var j = 0u; j < 3u; j++) {
            let at = origin + t * ray;
            let uv = optics_project(at);
            if uv.z < 0.0 { break; }
            var sample = gather_at(uv.xy);
            if sample.distance <= 0.0 || sample.point.y <= origin.y + 0.045
                || !in_box(sample.point, body) { break; }
            let coverage = fall_coverage(sample);
            if coverage <= 0.018 { break; }
            let relative = sample.point - origin;
            let travel = dot(relative, ray);
            if travel < interval.x || travel > interval.y { break; }
            let error = length(relative - travel * ray);
            let radius = 0.10 + 0.032 * travel;
            let support = 1.0 - smoothstep(0.12 * radius, radius, error);
            sample.edge *= support * smoothstep(0.018, 0.21, coverage);
            if sample.edge > best.edge { best = sample; }
            if support >= 0.995 { return best; }
            // One Newton step on distance to the camera. A grazing ray
            // has no well-conditioned step. Let the next seed take it.
            let line = at - camera;
            let rate = dot(ray, line);
            if abs(rate) < 0.05 * length(line) { break; }
            t += (sample.distance * sample.distance - dot(line, line)) / (2.0 * rate);
            if t < lo || t > interval.y { break; }
        }
    }
    return best;
}

fn trace_source(
    origin: vec3f, ray: vec3f, interval: vec2f, body: OpticsBody, registered: bool, side: f32,
) -> GatherHit {
    if registered && body.low.w > 0.0 {
        if side != 0.0 || ray.y <= 0.0 { return empty_hit(); }
        return reflected_fall(origin, ray, interval, body);
    }
    return trace(origin, ray, interval, body, registered, vec2(0.0), side);
}
