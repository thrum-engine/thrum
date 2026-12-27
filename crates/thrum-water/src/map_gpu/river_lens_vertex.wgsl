    // Resolve the river column at each vertex crossing the lens. The
    // near plane clips this sheet before fragment refinement can run.
    // A view without underwater compositing can approach the water too.
    // Its lattice is unchanged, so only the vertical correction applies.
    if !sea && !use_surf && water.long_covariance[1].w >= 0.0 {
        let delta = abs(world - view.camera_xyz_time.xyz);
        let distance = max(max(delta.x, delta.y), delta.z);
        let id = surface_body(body);
        if distance < 2.0 * vertex.z && sampled_river(id) {
            var height = river_column_level(world.xz, vertex.z, surface_vertex(world.xz, body), 0.0);
            // A wake cell can fill the lens. Resolve its corner over two
            // focused node intervals before both the raster and lens cut.
            if distance < 2.5 * lens_near {
                let radius = 2.0 * lens_near / (RIVER_LENS_CELLS - 1.0);
                let weight = 1.0 - smoothstep(1.35 * lens_near, 2.5 * lens_near, distance);
                height += weight * wake_lens_bias(world.xz, radius);
            }
            // The unfocused grid still meets the sea's unmodified lattice.
            // Keep the receiver's displacement shared along that edge.
            let weight = select(inland_weight(world.xz, id), 1., RIVER_LENS);
            world.y = mix(world.y, height, weight * (1. - smoothstep(vertex.z, 2.0 * vertex.z, distance)));
            clip = river_clip(world);
        }
    }
