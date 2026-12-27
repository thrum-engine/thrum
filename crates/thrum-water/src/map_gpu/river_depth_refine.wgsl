
fn river_ownership_point(world: vec2<f32>, rest: vec2<f32>, transformed: bool) -> vec2<f32> {
    return select(world, rest, transformed);
}

// From below, a grazing ray can travel metres along the river for a few
// centimetres of rise. Limit the trial height to a step that stays within
// one mesh spacing of the underside seen by this pixel.
fn river_trial_in_bounds(height: f32, limit: f32, below: bool, shift: vec2<f32>, spacing: f32) -> bool {
    return abs(height) <= max(0.25, limit) && (!below || dot(shift, shift) <= spacing * spacing);
}

fn river_sheet_height(
    point: vec2<f32>, spacing: f32, row: SurfaceRow, raster: f32, datum: f32,
    transformed: bool, weight: f32, slack: f32,
) -> f32 {
    if weight == 0.0 { return raster; }
    var physical = raster + (row.level - datum);
    if !transformed {
        // The near plane clips triangles before any pixel can move an
        // intersection. Use exactly the raster edge there, and bring the
        // column correction back over the first half cell. The lens cut
        // calls this same function.
        var fade = 1.0;
        if RIVER_LENS && map.bodies[row.body].layers.x == 2u {
            let plane = river_near_plane();
            let clearance = dot(plane, vec4(point.x, raster, point.y, 1.0));
            fade = smoothstep(0.0, 0.5 * spacing, clearance);
            if fade == 0.0 { return raster; }
        }
        physical = mix(raster, river_column_level(point, spacing, row, slack), fade);
    }
    return mix(raster, physical, weight);
}

// How exactly the drawn place is found, as a share of a pixel. A height that is out by some
// centimetres moves the place along the pixel's own ray by less than that of a pixel's footprint
// once it is far enough away, so distant water settles in a step or two.
const RIVER_PRECISION: f32 = 0.1;

// How far from where it was read a row of the map still answers for the water. Off the shore a lake is
// one sheet, and only its waves' heights are wanted again. In a current the ripples have been carried
// here for seconds, so a small move is all that leaves them where they were.
const RIVER_NEAR: f32 = 0.1;
fn river_reach(row: SurfaceRow) -> f32 {
    let furthest = select(RIVER_NEAR, 1e6, all(row.current == vec2(0.0)));
    return clamp(row.level - row.bed - row.swash - 0.1, 0.0, furthest);
}

// Whether the opaque scene hides whatever this pixel's water can be. This pass writes its own depth,
// so the depth test comes after the shader, and without this a lake behind a hill would cost what
// one in view does. The solved place is within `limit` of the mesh's height and on the same ray.
fn river_hidden(world: vec3<f32>, opaque: f32, limit: f32) -> bool {
    let sight = world - view.camera_xyz_time.xyz;
    let rise = (opaque / length(sight) - 1.0) * sight.y;
    return opaque > 0.0 && sight.y < 0.0 && rise > limit;
}

@fragment fn river_fragment(input: VertexOut) -> RiverOutput {
    // Derivatives describe the rasterized triangle's map back to rest space.
    let x = dpdx(input.world);
    let y = dpdy(input.world);
    let rest_x = dpdx(input.rest);
    let rest_y = dpdy(input.rest);
    let transformed = input.surf_weight > 0.0;
    let mesh_level = input.river.x;
    let retained = input.world.y - mesh_level;
    let retained_gradient = vec2(dpdx(retained), dpdy(retained));
    let mesh_gradient = vec2(x.y, y.y);
    let mesh_det = cross2(x.xz, y.xz);
    let wave_limit = max(0.25, length(water.heights));
