    // The lens is narrower than one inland cell. Concentrate existing
    // nodes there before sampling waves, sharing this lattice with the
    // underwater cut. A surf cache already owns its rest positions.
    var lens_near = 0.0;
    if RIVER_LENS && !sea && !SURF_CACHE_ENABLED && water.long_covariance[1].w >= 0.0 {
        let eye = view.camera_xyz_time.xyz;
        let plane = river_near_plane();
        let near = -dot(plane, vec4(eye, 1.0)) / length(plane.xyz);
        let m = view.view_proj;
        let centre = eye.xz + near * vec2(m[0].w, m[2].w);
        let limit = RIVER_LENS_CELLS;
        if length(rest - centre) < 4.0 * limit * vertex.z && near > 0.0 && sampled_river(surface_body(body)) {
            // At a tidal mouth the swell can carry the focused patch
            // past the lens. Estimate the rest place before clustering.
            let row = surface_vertex(centre, body);
            let swell = field_at(centre, vertex.z, row).displacement.xyz;
            let drift = swell.xz * min(1.0, limit * vertex.z / max(length(swell.xz), 0.00001));
            let offset = rest - centre + drift;
            let cells = length(offset) / vertex.z;
            let above = abs(row.level + swell.y - eye.y);
            let scale = clamp(near / (RIVER_LENS_CORE * vertex.z), 0.02, 1.0);
            lens_near = near;
            // Keep the near cut at full resolution, then grow cell
            // widths quadratically until they meet the regular grid.
            // Integrating 1 - t² gives 2/3 of the transition width.
            // This caps the pull at limit cells, with no abrupt step
            // from the core straight to the half-metre triangles.
            let span = 1.5 * (limit - RIVER_LENS_CORE);
            let t = clamp((cells - RIVER_LENS_CORE) / span, 0.0, 1.0);
            let pull = min(cells, RIVER_LENS_CORE) + span * t * (1.0 - t*t / 3.0);
            let gain = (1.0 - smoothstep(0.10, 0.36, above))
                * (1.0 - smoothstep(RIVER_LENS_CORE + span, 3.0 * limit, cells));
            rest -= offset * ((1.0 - scale) * gain * pull / max(cells, 0.00001));
        }
    }
