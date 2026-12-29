const MAX_WIDE_PENUMBRA_TEXELS: f32 = 64.0;

// On the last map only, a distant caster can have a much wider penumbra
// than eight texels. Interior receivers have spare raster around them.
// Leave space for bilinear taps and retain the standard guard at the fringe.
fn far_penumbra_support(receiver: CascadeReceiver, size: f32) -> f32 {
    let edge = min(receiver.uv, 1.0 - receiver.uv) * size;
    return clamp(min(edge.x, edge.y) - 1.0, SUN_SEARCH_TEXELS, MAX_WIDE_PENUMBRA_TEXELS * terrain_shadow_aperture());
}

// Largest blocker radius that can earn weight at a distant tap. Reverse Z
// tops out at one. Projecting the receiver plane onto a texel can increase
// that gap by |gradient| times its UV offset. Disk offsets are inside the
// unit circle. Two more texels cover the bilinear corners (sqrt(2)) and
// address rounding. Round the bound outwards before comparing to a knot.
fn distant_radius_bound(receiver: CascadeReceiver, size: f32, support: f32, gap_to_texels: f32) -> f32 {
    let plane_step = length(receiver.gradient) / size;
    let ceiling = max(0.0, 1.0 - receiver.depth);
    return (ceiling + (support + 2.0) * plane_step) *
        (1.00001 * gap_to_texels / receiver.metres_to_depth);
}

// Integrate angular coverage without asking a sparse depth search whether
// the Sun is fully visible. A caster contributes to the two neighbouring
// projected radii, with complementary weights as its separation changes.
fn distant_visibility(layer: u32, receiver: CascadeReceiver, size: f32, support: f32, lower: f32) -> f32 {
    let gap_to_texels = SUN_TAN_RADIUS / receiver.texel_metres;
    let upper = distant_radius_bound(receiver, size, support, gap_to_texels);
    if upper < SUN_SEARCH_TEXELS { return 1.0; }
    // Clip the footprint, not the depth bands or their angular patterns.
    // Crossing a raster guard then moves taps without changing their weights.
    let radii = vec4(SUN_SEARCH_TEXELS, 16.0, 32.0, MAX_WIDE_PENUMBRA_TEXELS);
    let centre = receiver.uv * size - 0.5;
    var coverage = 0.0;
    for (var band = 0u; band < 4u; band++) {
        let radius = radii[band];
        let left = radii[max(band, 1u) - 1u];
        // Beyond the first knot a band is zero up to its left neighbour.
        if left > upper { break; }
        let right = radii[min(band + 1u, 3u)];
        // The end knots own the entire tail beyond their last neighbour.
        let from_left = select(0.0, 1.0 / max(radius - left, 1e-5), band > 0u);
        let from_right = select(0.0, 1.0 / max(right - radius, 1e-5), band < 3u);
        // Spend the dense pattern where the disk covers tens of texels.
        // Each pattern still spans the whole disk, not just its inner taps.
        let taps = select(8u, 24u, band == 2u);
        var band_coverage = 0.0;
        for (var tap = 0u; tap < taps; tap++) {
            let pixel = centre + SHADOW_DISK[tap * 32u / taps] * min(distant_terrain_footprint(radius), support);
            let gaps = caster_cell_gaps(layer, receiver, floor(pixel), size, vec2(0.0));
            if all(gaps <= vec4(lower)) { continue; }
            let f = fract(pixel);
            let inverse = 1.0 - f;
            let offset = gaps * gap_to_texels - vec4(radius);
            let weight = max(vec4(0.0), 1.0 - max(-offset * from_left, offset * from_right));
            let covered = select(vec4(0.0), weight, gaps > vec4(lower));
            band_coverage += dot(covered, vec4(inverse.x * inverse.y, f.x * inverse.y, inverse.x * f.y, f.x * f.y));
        }
        coverage += band_coverage / f32(taps);
    }
    return clamp(1.0 - coverage, 0.0, 1.0);
}

fn distant_cascade(index: u32, receiver: ShadowReceiver, local: CascadeReceiver, size: f32,
    search_layer: u32, remote: CascadeReceiver, gap_bound: f32, split: f32, near: BlockerSearch,
    near_filtered: f32) -> f32 {
    var search_radius = 0.0;
    if search_layer + 1u == u32(shadows.profile.x) {
        // Each pixel has a support of its own here.
        sun_shares = false;
        search_radius = min(far_penumbra_support(remote, size), distant_terrain_footprint(gap_bound * SUN_TAN_RADIUS / remote.texel_metres));
    }
    // A short hit can determine a contact penumbra without deciding
    // the footprint of a ridge kilometres behind it. Past the last
    // cascade's eight-texel reach, split the search and comparisons.
    let wide = search_radius > SUN_SEARCH_TEXELS;
    let wide_mix = smoothstep(SUN_SEARCH_TEXELS, 12.0, search_radius);
    let distant_split = SUN_SEARCH_TEXELS * remote.texel_metres / SUN_TAN_RADIUS;
    var banded = near_filtered;
    // The first turn is the split one. The second compares everything at once.
    for (var turn = select(1u, 0u, wide); turn < 2u; turn++) {
        let upper = select(distant_split, NO_BLOCKER, turn == 1u);
        let far = nearest_blocker(search_layer, remote, size,
            min(SUN_SEARCH_TEXELS, gap_bound * SUN_TAN_RADIUS / remote.texel_metres), split, upper);
        let found = min(near_filtered,
            remote_visibility(index, receiver, local, size, split, upper, far.nearest, near));
        // Both the geometry bound and the raster guard can end the wide
        // path. Fade to the standard comparison as its footprint takes over.
        if turn == 1u { return select(found, mix(found, banded, wide_mix), wide); }
        banded = found;
        if banded > 0.0 {
            banded = min(banded, distant_visibility(search_layer, remote, size, search_radius, distant_split));
        }
        if wide_mix >= 1.0 { break; }
    }
    return banded;
}
