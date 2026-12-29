// Monotonic unsigned order of a rounded Num. In particular -0 and +0
// compare equal. A sill opens strictly above the connecting height.
fn lake_rank(value: f32) -> u32 {
    let b = bitcast<u32>(value);
    let bits = select(b, 0u, (b & 0x7fffffffu) == 0u);
    return select(~bits, bits | 0x80000000u, (bits >> 31u) == 0u);
}

fn lake_node(cell: Cell, k: u32, row: vec4f) -> vec4f {
    if (map.lake_mask.y | map.lake_mask.z) == 0u { return row; }
    let cut = textureLoad(bed_map, cell.corners[k], i32(map.lake_mask.x), 0);
    if cut.x == 0.0 { return row; }
    let index = u32(cut.x) - 1u;
    let mask = select(map.lake_mask.y, map.lake_mask.z, index >= 32u);
    if (mask & (1u << (index & 31u))) == 0u { return row; }
    let stage = map.lake_stages[index / 4u][index % 4u];
    let wet = lake_rank(cut.y) < lake_rank(stage);
    let beside = lake_rank(cut.z) < lake_rank(stage);
    let ground = cell.heights[k];
    if wet || beside {
        let height = select(min(stage, ground - 0.001), stage, wet);
        return vec4f(max(height, cut.w), row.yz, 1.0);
    }
    if cut.w > -3.4e38 { return vec4f(cut.w, row.yz, 1.0); }
    return vec4f(ground - 1.0, 0.0, 0.0, 0.0);
}
