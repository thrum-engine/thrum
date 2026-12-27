// A near blocker only counts between the receiver and its water exit. The
// exit still owns the air path. The two projections can see the same hull.
fn submerged_sun_visibility(point: vec3<f32>, exit: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> f32 {
    return submerged_beam(point, exit, dx, dy, 0.);
}

fn submerged_beam(point: vec3<f32>, exit: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, spread: f32) -> f32 {
    let path = distance(exit, point);
    let air = point_sun_sample(exit, false, path * spread);
    let metrics = shadows.refracted_metrics;
    let range = distance(point, shadows.eye.xyz);
    if range >= metrics.x || air <= 0.0 || exit.y <= point.y { return air; }

    let matrix = shadows.refracted_view_proj;
    let size = f32(SHADOW_REFRACTED_SIZE);
    let p = (matrix * vec4(point, 1.0)).xyz;
    let centre = (p.xy * vec2(0.5, -0.5) + 0.5) * size - 0.5;
    let first = floor(centre);
    let fraction = centre - first;
    let edge = metrics.y * metrics.z;
    // At an opaque receiver compare against its plane at each texel.
    // Shaft samples are points in the medium and supply zero derivatives.
    let plane = cross((matrix * vec4(dx, 0.0)).xyz, (matrix * vec4(dy, 0.0)).xyz);
    let pixel = vec2(-2.0, 2.0) / size;
    var slope = vec2(0.0);
    if abs(plane.z) > 1e-20 {
        slope = pixel * plane.xy / plane.z;
    }
    let bias = clamp(0.25 * max(abs(slope.x), abs(slope.y)), metrics.w, 8.0 * metrics.w);
    let surface = cross(matrix[0].xyz, matrix[2].xyz);
    if abs(surface.z) <= 1e-20 { return air; }
    let upper = (matrix * vec4(exit, 1.0)).z;
    let tilt = pixel * surface.xy / surface.z;

    var occluder = 0.0;
    var blocked = 0.0;
    for (var corner = 0u; corner < 4u; corner++) {
        let offset = vec2(f32(corner & 1u), f32(corner >> 1u));
        let texel = first + offset;
        let address = vec2<i32>(texel) + vec2(i32(SHADOW_HEIGHT_SIZE), 0);
        let depth = textureLoad(shadow_maps, address, SHADOW_HEIGHT_LAYER, 0);
        let delta = texel - centre;
        let gap = depth - p.z;
        if gap <= 0.06 * edge || gap - dot(slope, delta) <= bias { continue; }
        let weight = mix(1.0 - fraction, fraction, offset);
        let cover = weight.x * weight.y * smoothstep(-edge, edge, upper + dot(tilt, delta) - depth);
        blocked += cover;
        occluder += cover * gap;
    }
    let near = 1.0 - smoothstep(0.75 * metrics.x, metrics.x, range);
    if spread == 0. || path < 1.e-5 { return min(air, 1.0 - blocked * near); }

    // A blocker near the receiver only covers the part of the ray cone
    // between them. Start there, even when the surface is metres away.
    let gap = min(path, occluder / max(blocked * metrics.z, 1.e-12));
    let travel = mix(path, gap, smoothstep(0., .2, blocked));
    let radius = spread * travel / metrics.y;
    let reach = (matrix * vec4(exit - point, 0.)).xy * vec2(0.5, -0.5) * size * (travel / path);
    let extent = max(radius, length(reach));
    if extent > .5 {
        var sum = 0.;
        for (var i = 0u; i < 16u; i++) {
            let sample = SUBMERGED_DISC[i] * radius;
            let candidate = clamp(round(centre + reach + sample), vec2(0.), vec2(size - 1.));
            let texel = vec2<i32>(candidate) + vec2(i32(SHADOW_HEIGHT_SIZE), 0);
            let blocker = textureLoad(shadow_maps, texel, SHADOW_HEIGHT_LAYER, 0);
            let delta = candidate - centre;
            let segment = blocker - p.z;
            if segment > 0.06 * edge && segment - dot(slope, delta) > bias {
                let fraction = clamp(segment / (metrics.z * travel), 0., 1.);
                let valid = 1. - smoothstep(fraction * radius, fraction * radius + 1., length(delta - fraction * reach));
                sum += valid * smoothstep(-edge, edge, upper + dot(tilt, delta) - blocker);
            }
        }
        blocked = mix(blocked, sum * (1. / 16.), smoothstep(.5, 1.5, extent));
    }
    return min(air, 1.0 - blocked * near);
}
