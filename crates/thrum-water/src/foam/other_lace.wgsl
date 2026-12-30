 else if sheets && all(row.current == vec2(0.0)) {
        lace = swash_cover(stocks,material,clamp(face,0.,1.),grain,plume);
    } else {
        lace = carried_lace(stocks, point.xz, row.current, footprint);
    }
