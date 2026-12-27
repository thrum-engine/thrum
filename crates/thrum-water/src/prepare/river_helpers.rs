use thrum_render::contribution::SceneSurface;
use thrum_water_model::{BodyKind, Map};

/// Whether any chart river body joins a non-chart receiving lake or sea body.
pub(super) fn has_river_receiver_join(map: &Map) -> bool {
    (0..super::map_gpu::BODY_LIMIT)
        .map_while(|body| map.body(body))
        .any(|body| {
            matches!(
                &body.kind,
                BodyKind::Chart(chart)
                    if chart.ends.iter().any(|end| {
                        !end.is_brink()
                            && map
                                .body(end.body)
                                .is_some_and(|joined| !matches!(joined.kind, BodyKind::Chart(_)))
                    })
            )
        })
}

/// WGSL helpers for river footprint motion, joins, and smooth river-bed transitions.
pub(super) const fn river_bed_helpers(has_rivers: bool, river_receiver_join: bool) -> &'static str {
    if !has_rivers {
        return "\nfn footprint_motion(point: vec2<f32>, row: SurfaceRow) -> CascadeMotion { return cascade_motion(point, row.current, row.track, water.carriage.w, water.carriage.y); }\n\
        fn footprint_has_joins(_row: SurfaceRow) -> bool { return false; }\n\
        fn river_bed(_row: SurfaceRow) -> bool { return false; }\n\
        fn river_bed_weight(_point: vec2<f32>, _row: SurfaceRow) -> f32 { return 0.0; }";
    }
    if river_receiver_join {
        return concat!("\n", include_str!("../surface/river_bed_join.wgsl"));
    }
    "\nfn footprint_motion(point: vec2<f32>, row: SurfaceRow) -> CascadeMotion { return river_surface_motion(point, row); }\n\
    fn footprint_has_joins(row: SurfaceRow) -> bool { return map.bodies[row.body].joins[0].w != 0.0; }\n\
    fn river_bed(row: SurfaceRow) -> bool { return map.bodies[row.body].layers.x == 2u; }\n\
    fn river_bed_weight(_point: vec2<f32>, row: SurfaceRow) -> f32 { return select(0.0, 1.0, map.bodies[row.body].layers.x == 2u); }"
}

/// Horizontal weather wind speed in metres per second, or zero when the scene has no weather wind.
pub(super) const fn weather_wind_speed(surface: &SceneSurface<'_>, shadowed: bool) -> &'static str {
    if surface.rain && shadowed && surface.shadow.is_some() {
        "fn weather_wind_speed() -> f32 { return length(shadows.weather_wind.xy); }"
    } else {
        "fn weather_wind_speed() -> f32 { return 0.0; }"
    }
}
