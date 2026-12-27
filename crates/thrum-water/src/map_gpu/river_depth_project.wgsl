    var work: RiverTrial;
    var surface = input;
    var depth = input.clip.z;
    let spacing = input.river.y;
    let weight = river_refinement(input.world.xz, surface_body(input.body), spacing);
    // A displaced receiving sheet can overlap a river even outside the
    // narrow join correction. Plain sheets take ownership at the world hit.
    var row = surface_pixel(river_ownership_point(input.world.xz, input.rest, transformed), input.body);
    let ndc = fma(input.clip.xy * view_aux.viewport_inv_viewport.zw, vec2(2.0, -2.0), vec2(-1.0, 1.0));
    let m = view.view_proj;
    let a = fma(-ndc, vec2(m[0].w), m[0].xy);
    let b = fma(-ndc, vec2(m[2].w), m[2].xy);
    let det = cross2(a, b);
    // A negative mode is reserved for the paired raster-only inspection.
    if water.long_covariance[1].w >= 0. && weight > 0.0 && row.owned && abs(det) > 0.001 && abs(mesh_det) > 1e-12 {
        // At a fixed height, the pixel's clip x/w and y/w are two linear
        // constraints on world x/z. Work in offsets from the mesh hit.
        work.reason = 6u; // Reaching the iteration cap without another exit.
        let clip = river_clip(input.world);
        let error = fma(-ndc, vec2(clip.w), clip.xy);
        let origin = solve_horizontal(a, b, -error, det);
        let vertical = fma(-ndc, vec2(m[1].w), m[1].xy);
        let direction = solve_horizontal(a, b, -vertical, det);
        let zoom = length(vec3(m[0].y, m[1].y, m[2].y));
        let settled = RIVER_PRECISION * 2.0 * clip.w * view_aux.viewport_inv_viewport.w / zoom;
        let below = river_submerged(vec2<i32>(input.clip.xy));
        // The map as it was last read, and where that was.
        var held = row;
        var held_at = vec2(0.0);
        var held_point = river_ownership_point(input.world.xz, input.rest, transformed);
        var held_datum = mesh_level;
        var height = 0.0;
        var previous_height = 0.0;
        var previous_residual = 0.0;
        var best_error = 1e30;
        var best_step = 0u;
        var bracketed = false;
        var opposite_height = 0.0;
        var opposite_residual = 0.0;
