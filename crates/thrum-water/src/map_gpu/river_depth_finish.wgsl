    // The refined hit has moved off the original raster triangle.
    let shaded = shade_water(surface, row, true, false);
    return RiverOutput(shaded.colour, shaded.motion, shaded.reactive, depth);
}
