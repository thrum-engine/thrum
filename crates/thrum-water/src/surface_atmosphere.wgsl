    // Slot zero carries the open sea, including the horizon skirt.
    // The last ring closes a planar mesh at infinity. Its far points
    // are still water hits and cannot see sky behind the cloud deck.
    var air: EnvironmentAerial;
    if input.body==0u {
        // At the horizon the ray through the centre can travel
        // arbitrarily far. Estimate the path to the angular midpoint
        // of the part of this pixel covered by water.
        var endpoint = input.world;
        if v.y >= 0. && v.y < 0.035 {
            let d = length(input.world - view.camera_xyz_time.xyz);
            let m = view.view_proj;
            let x = vec3(m[0].x, m[1].x, m[2].x);
            let y = vec3(m[0].y, m[1].y, m[2].y);
            // Both axes contribute when the camera rolls.
            let slope = vec2(x.y, y.y) / max(vec2(1e-6), vec2(dot(x, x), dot(y, y)));
            let half_pixel = length(slope * view_aux.viewport_inv_viewport.zw) / max(1e-6, input.clip.w * d);
            if v.y < half_pixel {
                let fraction = 2. * v.y / (v.y + half_pixel);
                let centre = view.camera_xyz_time.xyz - v * (d * fraction);
                endpoint = mix(endpoint, centre, smoothstep(100., 300., d));
            }
        }
        air = environment_aerial_volume(endpoint, uv);
    } else {
        air=environment_aerial(input.world,uv);
    }
    let colour=(light*air.transmission+air.scatter)*environment_storage_scale();
    var opacity=surface_opacity(row,input.world,v.y);
    if OPTICS_ENABLED { opacity=smoothstep(0.0,OPAQUE_WATER_DEPTH,paths.edge_depth); }
