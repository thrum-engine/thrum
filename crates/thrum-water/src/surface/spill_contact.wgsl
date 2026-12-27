    // The projected mesh can straddle the advancing front. Intersect
    // its contact with the actual depth at the shading point.
    if pool.layers.x == 1u && pool.layers.z != 0u {
        let moving = smoothstep(0.0, 0.18, dot(row.current, row.current));
        let path = min(row.level - row.bed, paths.edge_depth);
        opacity = mix(opacity, smoothstep(0., 0.024, path), moving);
    }
