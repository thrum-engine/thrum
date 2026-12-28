fn mirror_hit(record: SecondaryViewRecord, depth_image: texture_2d_array<f32>, slot: i32, texel: vec2<i32>) -> vec4<f32> {
    let depth = mirror_load_depth(depth_image, texel, slot);
    let ndc = ((vec2<f32>(texel) + 0.5) / record.extent.xy) * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
    let hit = record.inverse_view_proj * vec4(ndc, depth, 1.0);
    return vec4(hit.xyz / hit.w, depth);
}

// A ray steeper than the flat reflection can see over scenery.
// Keep the correction near the horizon, within two degrees plus
// a share of the unresolved slope spread.
fn mirror_horizon(incidence: f32, rise: f32, slope: f32) -> f32 {
    let edge = min(incidence, 0.035 + 0.5 * slope);
    if rise >= edge || edge <= 0. { return 0.; }
    return 1. - smoothstep(0.10 * edge, 0.85 * edge, rise);
}

fn mirror_sharp(
    record: SecondaryViewRecord, colour: texture_2d_array<f32>, depth_image: texture_2d_array<f32>,
    linear: sampler, slot: i32, flat: vec3<f32>, pixel: vec2<f32>, depth: f32,
) -> vec4<f32> {
    let edge = record.extent.xy - 0.5;
    let size = record.extent.zw;
    let center = clamp(pixel, vec2(0.5), edge);
    let sharp = textureSampleLevel(colour, linear, center / size, slot, 0.0);
    let contact = 1.0 - smoothstep(1.25, 1.55, depth);
    if contact == 0.0 && sharp.a >= 1. {
        return sharp;
    }

    // At a shallow contact a subpixel strip of the nearest bank may be absent
    // from the mirror raster, exposing lit terrain behind it. Recover the
    // bank from nearby samples just above the plane, within its local footprint.
    let sight = distance(flat, record.camera.xyz);
    let span = sight / record.extent.y;
    let grazing = abs(flat.y - record.camera.y) / max(sight, 0.05);
    // At low angles a single mirror texel spans metres along the plane.
    let footprint = max(0.35, 3.4 * span / max(0.025, grazing));
    let radius = min(9., footprint);
    // A grazing ray can intersect the bank beyond the radius of
    // ordinary shallow contacts. The missing coverage of the sky
    // and the physical distance from the plane limit this repair.
    let far = smoothstep(6., 11., footprint);
    let reach = max(radius, min(sight, 3.4 * span / max(0.004, grazing)));
    if contact == 0. && far == 0. { return sharp; }
    // Project the vertical at this ray. Subtracting the level-plane
    // pixel from a tilted or rounded ray can reverse the direction.
    let up_axis = record.view_proj[1];
    let ndc = pixel / record.extent.xy * vec2(2., -2.) + vec2(-1., 1.);
    let up = (up_axis.xy - ndc * up_axis.w) * vec2(1., -1.) * record.extent.xy;
    let projected = vec2<i32>(center);
    let up_step = up / max(max(abs(up.x), abs(up.y)), 0.0001);
    let neighbour = vec2<i32>(clamp(center + up_step, vec2(0.5), edge));
    let contact_texel = clamp(neighbour, projected - 1, projected + 1);
    // Both the bilinear footprint and the contact correction stay within
    // one texel of the projected ray. A farther bank is a different ray.
    var fill = vec4(0.);
    for (var i = 0u; i < 2u; i++) {
        let candidate = select(projected, contact_texel, i == 1u);
        let hit = mirror_hit(record, depth_image, slot, candidate);
        let separation = distance(hit.xyz, flat);
        if hit.w > 0.0 && separation < reach && hit.y - flat.y < max(0.10, 7.0 * span) {
            let support = 1.0 - smoothstep(0.82 * radius, radius, separation);
            // The plane cuts the base of this bank, not its skyline.
            // Undo partial silhouette coverage near the cut. A covered
            // source texel retains at least half of its opaque colour.
            let sample = textureLoad(colour, candidate, slot, 0);
            let clipped = 1. - smoothstep(span, 2. * span, abs(hit.y - flat.y));
            let bank = mix(sample, sample / max(0.5, sample.a), clipped);
            if far > 0. && sharp.a < 1. && sample.a > 0.85 {
                let cut = max(span, distance(hit.xyz, record.camera.xyz) / record.extent.y);
                let at_cut = 1. - smoothstep(1.7 * cut, 2.6 * cut, abs(hit.y - flat.y));
                let near = 1. - smoothstep(0.85 * reach, reach, separation);
                let solid = smoothstep(0.85, 0.99, sample.a);
                let missing = (1. - sharp.a) * at_cut * near * far * solid;
                if bank.a * missing > fill.a { fill = bank * missing; }
            }
            if contact * support > 0. || (fill.a > 0. && sharp.a + fill.a >= 1.) {
                return mix(sharp + fill, bank, contact * support);
            }
        }
    }
    return sharp + fill;
}
