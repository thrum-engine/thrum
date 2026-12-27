        let river_id = surface_body(input.body);
        let play = water.long_covariance[1].w > 0.0 &&
            play_ray(transformed, below,
                view.camera_xyz_time.y, row.level, direction,
                map.flow_layers[river_id].x, map.bodies[river_id].layers.w);
        let has_chop = any(row.flow_gains > vec2(0.0));
        // The sub-metre bands use a bounded refinement at bank angles,
        // where the raster already has the chart's standing relief.
        work.play=play;
        work.chop=has_chop;
        let far_view = length(input.world.xz - view.camera_xyz_time.xz) > 4.0;
        let gale_shallow_graze = row.bed > -1e20 && row.level - row.bed < 0.75
            && length(water.heights.yzw) > 0.25
            && dot(direction, direction) > 25.0;
        let far_limit = select(5u, 7u, gale_shallow_graze);
        let base_limit = select(select(12u, far_limit, far_view), far_limit, has_chop);
        let limit = select(base_limit, 2u, water.overlay.w <= 2u && !below);
        for (var i = 0u; i < limit; i++) {
