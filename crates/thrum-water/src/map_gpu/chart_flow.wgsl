// Flow gains and power follow the same sample brackets, wetting thresholds
// and join weights as the immutable level and current fields.
fn chart_flow(cell: Cell, body: BodyRecord, first: u32) -> vec3<f32> {
    if first == 0u || !cell.inside { return vec3(0.0); }
    let upper = i32(body.joins[0].w);
    let interval = max(0, upper - i32(body.level.w));
    var result = vec3(0.0);
    for (var k = 0u; k < 4u; k++) {
        let corner = cell.corners[k];
        let lo = textureLoad(bed_map, corner, i32(first) + interval, 0).xyz;
        var value = lo;
        if upper != 0 {
            let hi = textureLoad(bed_map, corner, i32(first) + interval + 1, 0).xyz;
            let wetting = textureLoad(bed_map, corner, upper, 0).w;
            let weight = body.joins[1].w;
            if wetting < 0.0 {
                value = mix(lo, hi, weight);
            } else if weight <= wetting && weight < 1.0 {
                value = mix(lo, vec3(0.0), select(1.0, weight / wetting, wetting > 0.0));
            } else {
                value = hi * select(1.0, (weight - wetting) / (1.0 - wetting), wetting < 1.0);
            }
        }
        result += value * cell.weights[k];
    }
    return result;
}
