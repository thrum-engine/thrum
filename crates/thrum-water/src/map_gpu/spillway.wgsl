fn spill_column(at: vec2<i32>, body: BodyRecord, extent: vec2<i32>) -> vec4<f32> {
    if any(at < vec2(0)) || any(at >= extent) { return vec4(0.0); }
    return textureLoad(bed_map, at, i32(body.layers.z), 0);
}

fn spill_drop(sample: vec4<f32>, body: BodyRecord, here: f32, ground: f32) -> f32 {
    if sample.x <= 0.0 || sample.w == body.ends[1].y { return 0.0; }
    let near = map.bodies[u32(body.ends[1].z)].level;
    let downstream = max(near.x + near.y, ground + sample.x);
    return max(0.0, here - downstream);
}

fn spill_gradient(cell: Cell, body: BodyRecord) -> vec2<f32> {
    let origin = vec2<i32>(body.ends[0].xy);
    let extent = vec2<i32>(body.ends[0].zw);
    var level = cell.heights;
    for (var k = 0u; k < 4u; k++) {
        let sample = spill_column(cell.corners[k] - origin, body, extent);
        let here = body.level.x + body.level.y;
        let elevation = here - spill_drop(sample, body, here, level[k]);
        let own = select(max(here,level[k]+sample.x),here+sample.x,sample.x<0.);
        level[k] = select(elevation, own, sample.w == body.ends[1].y);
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
    var drawdown = vec4(0.0);
    var toe = 0.;
    for (var k = 0u; k < 4u; k++) {
        let local = cell.corners[k] - origin;
        let sample = spill_column(local, body, extent);
        if sample.w == body.ends[1].y && sample.x < 0.0 {
            let depth = max(0.,still.water.x - cell.heights[k] + sample.x);
            drawdown += cell.weights[k]*vec4(-sample.x,sample.yz,depth);
        } else if sample.w == body.ends[1].y {
            column += cell.weights[k] * sample.xyz;
            if sample.x == 0.0 {
                toe += cell.weights[k] * max(0., still.water.x - cell.heights[k]);
            }
        } else if sample.x > 0.0 {
            let drop = spill_drop(sample, body, still.water.x, cell.heights[k]);
            drawdown += cell.weights[k] * vec4(drop, sample.yz, sample.x);
        }
    }
    if all(column == vec3(0.0)) && drawdown.x <= 0.0 { return still; }
    var level = still.water.x;
    if column.x > 0.0 && drawdown.x <= 0.0 {
        level = max(level, min(body.ends[1].x, cell.bed + column.x + toe));
    }
    if drawdown.x > 0.0 {
        level -= drawdown.x;
        column = vec3(drawdown.w, drawdown.yz);
        toe = 0.;
    }
    if level <= cell.bed { return MapRow(vec3(level,0.0,0.0),still.gains); }
    let depth = max(1e-6, max(column.x+toe, level - cell.bed));
    var current = column.yz / depth;
    let speed2 = dot(current, current);
    let head = select(body.ends[1].x - level, drawdown.x, drawdown.x > 0.0);
    let allowed = max(0.0, 2. * 9.81 * head);
    if speed2 > allowed { current *= sqrt(allowed / speed2); }
    return MapRow(vec3(level, current), still.gains);
}
