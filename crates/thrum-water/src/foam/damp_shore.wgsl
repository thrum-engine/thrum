const FILM_DAMP: bool = true;
fn film_support(ground: vec3f, body: u32, row: SurfaceRow) -> ShoreSupport {
    let wet = film_wet_shore(ground, body, body == map.size_count_sea.w);
    let known = wet.w > 0.0;
    let level = select(row.level, wet.x, known);
    let reach = select(0.175 * row.swash, wet_shore_edge(wet) - level, known);
    let above = select(row.bed, ground.y, known) - level;
    // Keep the basin sheen visible across its support, then feather the rim.
    let fade_start = select(0.0, 0.85 * reach, wet.w == 2.0);
    return ShoreSupport(reach, above, fade_start, RUNUP_SURF && !known);
}
