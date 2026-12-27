fn spill_column(at: vec2<i32>, layer: u32, extent: vec2<i32>) -> vec3<f32> {
    if any(at < vec2(0)) || any(at >= extent) { return vec3(0.0); }
    return textureLoad(bed_map, at, i32(layer), 0).xyz;
}

fn spill_gradient(cell: Cell, body: BodyRecord) -> vec2<f32> {
    let origin = vec2<i32>(body.ends[0].xy);
    let extent = vec2<i32>(body.ends[0].zw);
    var level = cell.heights;
    for (var k = 0u; k < 4u; k++) {
        level[k] += spill_column(cell.corners[k] - origin, body.layers.z, extent).x;
    }
    return vec2(mix(level.y - level.x, level.w - level.z, cell.uv.y),
                mix(level.z - level.x, level.w - level.y, cell.uv.x)) / map.origin_spacing_margin.z;
}

// The receiving basin borrows its unused chart layer slot for a compact
// rectangle. UVs are in bed samples. Interpolate discharge before dividing
// by the local column depth, as in SpillPatch::row.
fn spill_row(cell: Cell, body: BodyRecord, still: MapRow) -> MapRow {
    if !SPILLWAY || body.layers.x != 1u || body.layers.z == 0u || !cell.inside { return still; }
    let origin = vec2<i32>(body.ends[0].xy);
    let extent = vec2<i32>(body.ends[0].zw);
    let lower = cell.corners[0] - origin;
    if any(lower >= extent) || any(lower < vec2(-1)) { return still; }
    var column = vec3(0.0);
    for (var k = 0u; k < 4u; k++) {
        let local = cell.corners[k] - origin;
        column += cell.weights[k] * spill_column(local, body.layers.z, extent);
    }
    if column.x <= 0.0 { return still; }
    let level = min(body.ends[1].x, max(still.water.x, cell.bed + column.x));
    return MapRow(vec3(level, column.yz / max(1e-6, level-cell.bed)), still.gains);
}
