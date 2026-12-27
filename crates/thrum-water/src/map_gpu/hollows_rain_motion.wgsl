    let row = surface_pixel(vertex.xy, slot);
    let motion = cascade_motion(vertex.xy, row.current, row.track, water.carriage.w, water.carriage.y);
    let rain = rain_geometry(vertex.xy, rectangle.origin_spacing.z, row, motion);
