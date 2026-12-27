fn film_ground(_input: SheetVertex) -> vec3f { return vec3f(1e10); }

fn receiving_fade(_input: SheetVertex, _width: f32) -> f32 {
    return 1.0;
}

fn strand_clearance(_input: SheetVertex, _width: f32, _writes_depth: bool) -> f32 {
    return 1.0;
}
