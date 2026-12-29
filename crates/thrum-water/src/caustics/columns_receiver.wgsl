// Losing the irradiance ladder changes the gain, never the immersed boundary.
fn sun_path(point: vec3<f32>, toward_sun: vec3<f32>) -> SunPathSample {
    let column = caustic_column(
        point.xz, sun_path_mapping.column_bounds, sun_path_mapping.outside_column, sun_path_columns,
    );
    if column.w == 0.0 { return SunPathSample(point, 1.0, false); }
    let path = caustic_path(
        point, toward_sun, column.x, sun_path_mapping.window, sun_path_mapping.quality.x, sun_path_columns,
    );
    return SunPathSample(path.exit, 1.0, path.depth > 0.0);
}
