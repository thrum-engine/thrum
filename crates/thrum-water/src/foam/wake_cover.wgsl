    if row.track.w == 0. {
        wet = smoothstep(0.002, 0.021, sample.stocks.w);
        if wet > 0. {
            let flow = row.current + wake_velocity(point.xz, 0.);
            let carried = wake_reading(sample.stocks, point.xz, flow, row.current, footprint);
            *plume = wake_plume(air, carried, footprint, wet);
            wake = wake_lace(carried, sample.stocks, footprint, grain);
            if wet == 1. {
                return vec4(air, wake, fresh_share(sample.stocks), stocks.w);
            }
            *grain *= wet;
        }
    }
