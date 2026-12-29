const FILM_DAMP: bool = false;
fn film_support(ground: vec3f, body: u32, row: SurfaceRow) -> ShoreSupport {
    return ShoreSupport(0.175 * row.swash, row.bed - row.level, 0.0, RUNUP_SURF);
}
