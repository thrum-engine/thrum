    if map.flow_layers[row.body].x != 0u {
        lace = river_foam_cover(stocks, point.xz, row.current, row.track, footprint);
    } else if sheets && all(row.current == vec2(0.0)) {
        lace = swash_cover(stocks,material,clamp(face,0.,1.),grain);
    } else {
        lace = carried_lace(stocks, point.xz, row.current, footprint);
    }
