fn reflection_bed(point: vec2<f32>) -> f32 {
    let cell = map_cell(point);
    return select(-1e30, cell.bed, cell.inside);
}

fn surface_body(slot: u32) -> u32 {
    return select(slot - 1u, map.size_count_sea.w, slot == 0u);
}

// Keep a common displacement for the two mesh cells at a join. Use the
// same handoff for short-wave phase and shallow-water attenuation.
fn inland_blend(point: vec2f, chart: BodyRecord, e: u32) -> f32 {
    let edge = chart.ends[e];
    let span = edge.zw - edge.xy;
    let offset = point - edge.xy;
    let distance = length(offset - span * clamp(dot(offset, span) / dot(span, span), 0.0, 1.0));
    let spacing = map.origin_spacing_margin.z;
    return smoothstep(2.0 * spacing, max(6.0 * spacing, chart.joins[e].y), distance);
}

fn inland_weight(point: vec2f, id: u32) -> f32 {
    let sea = map.size_count_sea.w;
    if id == sea { return 0.; }
    let chart = map.bodies[id];
    var weight = 1.;
    for (var e = 0u; e < chart.layers.w; e++) {
        if u32(chart.joins[e].x) == sea {
            weight = min(weight, inland_blend(point, chart, e));
        }
    }
    return weight;
}
