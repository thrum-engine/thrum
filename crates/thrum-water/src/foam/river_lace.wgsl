{
        let rough = river_foam_cover(sample.stocks, point, row.current, row.track, footprint, false,
            clamp(9. * (point.y - row.level), -1.0, 1.0), water.carriage, water.crest_now.group.w);
        lace = rough.x;
        *grain += vec4(rough.zw, rough.z + rough.w, 0.) * (1. - wet);
        air = min(1., air * rough.y);
    }
