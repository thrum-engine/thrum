// What rain does to a surface: it fills the pores, which darkens it, lays a film over it, which
// shines, and stands in puddles where the ground is level or hollow. All of it is worked out from where
// the surface is, so nothing is kept from one picture to the next.

// Texels between a place and those round it that say whether it is a hollow: the better part of a metre.
const RAIN_HOLLOW: i32 = 9;

struct RainReach {
    // The share of the drops that come through.
    open: f32,
    // Whether the surface is itself what stands in the rain's way here, and not somebody who walks there.
    stands: bool,
    // How far the ground round it is above it, in metres.
    hollow: f32,
}

fn rain_depth(texel: vec2<i32>) -> f32 {
    let at = clamp(texel, vec2(0), vec2(i32(SHADOW_RAIN_SIZE) - 1));
    return textureLoad(shadow_maps, at + vec2(0, i32(SHADOW_REFRACTED_SIZE)), SHADOW_HEIGHT_LAYER, 0);
}

fn rain_reach(at: vec3<f32>, facing: vec3<f32>) -> RainReach {
    let metrics = shadows.rain_metrics;
    let range = distance(at, shadows.eye.xyz);
    if range >= metrics.x { return RainReach(1.0, true, 0.0); }
    let lifted = at + 2.0 * metrics.y * facing;
    let p = (shadows.rain_view_proj * vec4(lifted, 1.0)).xyz;
    let centre = (p.xy * vec2(0.5, -0.5) + 0.5) * f32(SHADOW_RAIN_SIZE) - 0.5;
    let first = floor(centre);
    let part = centre - first;
    var open = 0.0;
    var nearest = 1.0;
    for (var corner = 0u; corner < 4u; corner++) {
        let offset = vec2(f32(corner & 1u), f32(corner >> 1u));
        let depth = rain_depth(vec2<i32>(first + offset));
        let weight = mix(1.0 - part, part, offset);
        open += weight.x * weight.y * f32(depth <= p.z + metrics.w);
        nearest = min(nearest, abs(depth - p.z));
    }
    var hollow = 0.0;
    let stands = nearest < 4.0 * metrics.y * metrics.z;
    if stands && facing.y > 0.9 {
        // Opposite places are taken together, so a slope is no hollow. One beside a step is not asked.
        let middle = vec2<i32>(round(centre));
        let here = rain_depth(middle);
        for (var way = 0u; way < 2u; way++) {
            let step = select(vec2(RAIN_HOLLOW, 0), vec2(0, RAIN_HOLLOW), way == 1u);
            let sides = (vec2(rain_depth(middle + step), rain_depth(middle - step)) - here) / metrics.z;
            if all(abs(sides) < vec2(0.4)) { hollow += 0.25 * (sides.x + sides.y); }
        }
    }
    let far = smoothstep(0.75 * metrics.x, metrics.x, range);
    return RainReach(mix(open, 1.0, far), stands, hollow * (1.0 - far));
}

struct RainWetted {
    base: vec3<f32>,
    roughness: f32,
    normal: vec3<f32>,
}

fn rain_wetted(at: vec3<f32>, facing: vec3<f32>, base: vec3<f32>, metalness: f32, roughness: f32,
               normal: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> RainWetted {
    let dry = RainWetted(base, roughness, normal);
    let wet = shadows.rain_state.x;
    if wet <= 0.0 { return dry; }
    let faces = smoothstep(-0.2, 0.4, dot(facing, shadows.rain_from.xyz));
    if faces <= 0.0 { return dry; }
    // Splashes and gusts leave no straight edge under a roof.
    let fray = vec2(rain_noise(at.xz * 2.3), rain_noise(at.zx * 2.3 + 31.0)) - 0.5;
    let reach = rain_reach(at + vec3(fray.x, 0.0, fray.y) * (0.5 * max(facing.y, 0.0)), facing);
    let caught = reach.open * faces;
    if caught <= 0.004 { return dry; }
    // It dries here before there. Whoever walks through the pattern does not wear it.
    var pattern = 0.5;
    if reach.stands { pattern = 0.65 * rain_noise(at.xz * 0.45 + 0.3 * at.y) + 0.35 * rain_noise(at.zx * 1.7 + at.y); }
    let pores = caught * smoothstep(0.0, 0.45, 1.25 * wet - 0.3 * pattern);
    let film = caught * smoothstep(0.2, 0.95, 1.2 * wet - 0.4 * pattern);
    let porous = clamp((roughness - 0.3) / 0.45, 0.0, 1.0) * (1.0 - metalness);
    // Water in the pores throws light back into the surface, which takes more of it each time.
    let soaked = 0.98 * 0.42 * base / max(vec3(0.01), vec3(1.0) - 0.58 * base);
    var out = RainWetted(mix(base, soaked, pores * porous),
        mix(roughness, min(roughness, 0.12 + 0.22 * roughness), film),
        normalize(mix(normal, facing, 0.45 * film)));
    let level = smoothstep(0.972, 0.994, facing.y);
    if !reach.stands || level <= 0.0 { return out; }
    let stood = mix(-0.15, 0.43, smoothstep(0.3, 1.0, wet)) + clamp(9.0 * reach.hollow, -0.4, 0.5);
    let pool = caught * level * smoothstep(0.0, 0.05, stood - pattern);
    if pool <= 0.0 { return out; }
    let rings = rain_rings(at.xz, sqrt(length(dx) * length(dy)));
    out.base = mix(out.base, 0.55 * soaked, pool);
    out.roughness = mix(out.roughness, min(roughness, 0.035 + rings.z), pool);
    out.normal = normalize(mix(out.normal, normalize(vec3(-rings.x, 1.0, -rings.y)), pool));
    return out;
}
