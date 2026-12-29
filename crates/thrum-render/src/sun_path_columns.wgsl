// Column-only fallback for a provider with a level plane and no local displacement.
fn sun_path(point: vec3<f32>, _toward_sun: vec3<f32>) -> SunPathSample {
    let bounds = sun_path_mapping.column_bounds;
    var column = sun_path_mapping.outside_column;
    if all(bounds.zw > vec2(0.0)) {
        let uv = (point.xz - bounds.xy) / bounds.zw;
        if all(uv >= vec2(0.0)) && all(uv < vec2(1.0)) {
            let at = vec2<i32>(uv * vec2<f32>(textureDimensions(sun_path_columns)));
            column = textureLoad(sun_path_columns, at, 0);
        }
    }
    let submerged = column.w != 0.0 && column.x > point.y;
    let exit = select(point, vec3(point.x, column.x, point.z), submerged);
    return SunPathSample(exit, 1.0, submerged);
}
