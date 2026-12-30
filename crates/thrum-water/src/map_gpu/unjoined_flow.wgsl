
// No connected ends can add another chart's current to this row.
// Keep the full cell, sample brackets and wetting of the displayed gauge.
fn map_flow(point: vec2<f32>, id: u32) -> vec3<f32> {
    if id == NO_BODY || map.bodies[id].layers.x != 2u { return vec3(0.0); }
    return chart_flow(map_cell(point), map.bodies[id], map.flow_layers[id].x);
}
