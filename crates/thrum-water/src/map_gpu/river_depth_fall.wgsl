    // The lip and its bank also occlude the headwater when seen from
    // below. No upward-facing trial can descend by more than wave_limit.
    // The shallow-bed correction only raises the chosen point.
    let range = gather_range(vec2u(input.clip.xy));
    let opaque = abs(range);
    let sight = input.world - view.camera_xyz_time.xyz;
    let rise = (1.0 - opaque / length(sight)) * abs(sight.y);
    if opaque > 0.0 && rise > wave_limit { discard; }
    // The projected lake, river and upper reach overlap in the image.
    // The same four-corner mask decides whether this sheet can own the pixel.
    let parent = map_cell(river_ownership_point(input.world.xz, input.rest, transformed));
    if MAP_CANDIDATES && parent.inside && (parent.candidates & (1u << surface_body(input.body))) == 0u { discard; }
