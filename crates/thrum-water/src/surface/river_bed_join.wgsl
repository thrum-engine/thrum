fn footprint_motion(point: vec2<f32>, row: SurfaceRow) -> CascadeMotion {
    return river_surface_motion(point, row);
}
fn footprint_has_joins(row: SurfaceRow) -> bool {
    return map.bodies[row.body].joins[0].w != 0.0;
}
fn river_bed(row: SurfaceRow) -> bool {
    return map.bodies[row.body].layers.x == 2u;
}
fn river_bed_weight(point: vec2<f32>, row: SurfaceRow) -> f32 {
    let id = row.body;
    if map.bodies[id].layers.x != 2u { return 0.0; }
    let ends = map.bodies[id].layers.w;
    let spacing = map.origin_spacing_margin.z;
    var weight = 1.0;
    for (var e = 0u; e < ends; e++) {
        let join = map.bodies[id].joins[e];
        if map.bodies[u32(join.x)].layers.x != 2u {
            let edge = map.bodies[id].ends[e];
            let span = edge.zw - edge.xy;
            let offset = point - edge.xy;
            let dist = length(offset - span * clamp(dot(offset, span) / dot(span, span), 0.0, 1.0));
            weight = min(weight, smoothstep(2.0 * spacing, max(6.0 * spacing, join.y), dist));
        }
    }
    return weight;
}
