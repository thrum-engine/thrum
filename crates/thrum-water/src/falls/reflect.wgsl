
fn fall_coverage(hit: GatherHit) -> f32 {
    return textureLoad(gathered_radiance, gather_texel(hit.pixel), 0).a;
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

// The wind-filtered normal represents the resolved wave. Near a bright
// fall, also sample the level surface and a slightly tilted small facet.
// Aim the tilt toward a visible fall to spend the extra ray there. Both
// rays still need a tagged depth and radiance hit in the scene gather.
fn resolve_level_fall(
    background: vec3<f32>, origin: vec3<f32>, view_ray: vec3<f32>, normal: vec3<f32>,
    reach: f32, mask: u32, fresnel: f32, resolved: GatherHit,
) -> vec3<f32> {
    let falls = mask & optics.shaft_extent.z;
    if falls == 0u || normal.y < 0.82 { return background; }
    if resolved.distance > 0.0 && fall_coverage(resolved) > 0.018 && resolved.edge > 0.4 {
        return background;
    }
    let up = vec3(0.0, 1.0, 0.0);
    var ray = reflect(-view_ray, up);
    var hit = trace_bodies(origin, ray, reach, falls, 0.0);
    if hit.edge < 0.30 {
        let body = optics.bodies[firstTrailingBit(falls)];
        let planar = (0.5 * (body.low.xyz + body.high.xyz) - origin) * vec3(1.0, 0.0, 1.0);
        let inward = normalize(planar + vec3(0.0001, 0.0, 0.0));
        let facet_ray = reflect(-view_ray, normalize(up + 0.088 * inward));
        let facet = trace_bodies(origin, facet_ray, reach, falls, 0.0);
        if facet.edge > hit.edge {
            hit = facet;
            ray = facet_ray;
        }
    }
    if hit.distance <= 0.0 { return background; }
    let along = dot(hit.point - origin, ray);
    let weight = 0.94 * hit.edge * reach_weight(along, reach)
        * smoothstep(0.82, 0.98, normal.y);
    return reflect_layer(ReflectionLayer(hit, along, weight), background, fresnel);
}
