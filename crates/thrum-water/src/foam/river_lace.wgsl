    if map.flow_layers[row.body].x != 0u {
        let rough = river_foam_cover(sample.stocks, point, row.current, row.track, footprint, false,
            clamp(9. * (point.y - row.level), -1.0, 1.0), water.carriage, water.crest_now.group.w);
        lace = rough.x;
        *grain += vec4(rough.zw, rough.z + rough.w, 0.) * (1. - wet);
        air = min(1., air * rough.y);
    } else if sheets && all(row.current == vec2(0.0)) {
        lace = swash_cover(stocks,material,clamp(face,0.,1.),grain,plume);
    } else {
        lace = carried_lace(stocks, point.xz, row.current, footprint);
    }
