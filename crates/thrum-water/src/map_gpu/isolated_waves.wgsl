// A chart without ends has no receiving phase. The gauge can move
// between layers, but the carried wave always comes from this row.
fn river_surface_motion(point: vec2<f32>, row: SurfaceRow) -> CascadeMotion {
    return cascade_motion(point, row.current, row.track, water.carriage.w, water.carriage.y);
}
