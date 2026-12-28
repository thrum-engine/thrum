    var row: SurfaceRow;
    var node: SurfaceField;
    var prior = vec4(0.);
    let has_history = track_history && water.level_dt_reset.z == 0.0;
    var surf_weight = 0.0;
    var tangent_x = vec3(1.0, 0.0, 0.0);
    var tangent_z = vec3(0.0, 0.0, 1.0);
    var surf_normal = vec3(0.0);
    var surf_variance = 0.0;
    var sheet_plane = vec4(0.0);
    var crest_map = vec3(1.0,0.0,1.0);
    let transformed = surf_current(index);
    // Normal taps and edge tests are relative to the ring centre.
    // Interpolate on the common quarter-metre-aligned lattice below.
    var local=vertex.xy/vertex.z;
    if SURF_CACHE_ENABLED && sea && vertex.z < 0.25 {
        let centre=vec2(water.long_covariance[6].w,water.long_covariance[7].w);
        local=(vertex.xy-centre)/vertex.z;
    }
    let use_surf = SURF_CACHE_ENABLED && transformed.w > 0.0;
    let edge = ring_edge(vertex.z, water.long_covariance[4].w>0.0);
    let at_edge = sea && max(abs(local.x),abs(local.y))>=edge;
    // Tap 0 is the node itself. At the edge of a ring, 1 and 2 are the nodes of the next one that it
    // lies between. One loop does it, because a shader compiles whatever it calls again at each call.
    let spacing = vertex.z * select(1.0, 2.0, at_edge);
    let coarse = vertex.xy / spacing;
    let p = anchor + floor(coarse) * spacing;
    let q = anchor + ceil(coarse) * spacing;
    let fraction = fract(coarse);
    let blend = select(0.5, max(fraction.x, fraction.y), SURF_CACHE_ENABLED);
    for (var tap = 0u; tap < 3u; tap++) {
        let place = select(select(q, p, tap == 1u), rest, tap == 0u);
        let there = surface_vertex(place, body);
        if tap == 0u {
            row = there;
            if at_edge { continue; }
        }
        let sampled = field_at_with_long(place, spacing, there, !use_surf);
        var moved = vec4(0.0);
        if has_history { moved = accepted_displacement(place, spacing, there, use_surf); }
        if tap < 2u {
            node = sampled;
            prior = moved;
            if tap == 0u || blend <= 0.0 || all(q == p) { break; }
        } else {
            node.waves = add_field(add_field(Field(), node.waves, 1.0 - blend), sampled.waves, blend);
            node.contact = mix(node.contact, sampled.contact, blend);
            node.shift = mix(node.shift, sampled.shift, blend);
            if has_history { prior = mix(prior, moved, blend); }
        }
    }
    var f = node.waves;
    var before = prior.xyz;
    // The overturning profile and free-wave contact are exclusive.
    // Pass the wind coordinates in the unused section-plane lanes.
    if !SURF_CACHE_ENABLED { sheet_plane = vec4(node.shift, node.contact.x, 0.); }
    if use_surf {
        surf_weight = 1.0;
        let short = surf_short_weights(index, PLUNGING_SURF);
        f.displacement = short.x * f.displacement + vec4(transformed.xyz, 0.0);
        f.velocity *= short.x;
        let previous_sample = surf_previous(index);
        before = short.y * before + previous_sample.xyz;
        surf_variance = previous_sample.w;
        if sea {
            let frame = sea_surf_frame(index, local, vertex.xyz, edge);
            surf_normal = frame.basis[1];
            if PLUNGING_SURF {
                sheet_plane = surf_exit_plane(index);
                tangent_x = frame.basis[0];
                tangent_z = frame.basis[2];
                crest_map=frame.label;
            }
        }
    }
    let wake=wake_at(rest,0.0);
    f.displacement.y+=wake.x;
    f.velocity.y+=wake.w;
    var inland = 0.;
    let water_depth = max(0., row.level - row.bed);
    let prev_depth = max(0., row.previous_level - row.bed);
    if !sea && !RUNUP_SURF && !use_surf && row.bed > -1e20 && min(water_depth, prev_depth) < 2. {
        inland = inland_weight(rest, surface_body(body));
        if inland > 0. {
            f.displacement = vec4(inland_displacement(f.displacement.xyz, water_depth, inland), f.displacement.w);
        }
    }
    var world=vec3(rest.x+f.displacement.x,row.level+f.displacement.y,rest.y+f.displacement.z);
    if inland > 0. && water_depth < 2.0 && world.y < row.level && (f.displacement.x != 0.0 || f.displacement.z != 0.0) {
        let displaced_bed = reflection_bed(world.xz);
        if displaced_bed > -1e20 {
            let displaced_depth = max(0.0, row.level - displaced_bed);
            let clearance = min(displaced_depth * 0.48, 0.16);
            let floor_y = min(row.level, displaced_bed + clearance);
            let shallow_w = inland * (1.0 - smoothstep(1.2, 2.0, displaced_depth));
            world.y = max(world.y, mix(world.y, floor_y, shallow_w));
        }
    }
    // Infinite final edge: clamp reverse-Z to the far plane, preserving the horizon.
    let horizon = sea && max(abs(vertex.x), abs(vertex.y)) >= 524288.0;
    if horizon {world=vec3(anchor.x+vertex.x*100.0,row.level,anchor.y+vertex.y*100.0);}
    var previous_wake_height = 0.0;
    if has_history { previous_wake_height = accepted_wake_height(rest); }
    before.y += previous_wake_height;
    if inland > 0. { before = inland_displacement(before, prev_depth, inland); }
    var old_world = vec3(rest.x, row.previous_level, rest.y) + before;
    if has_history && inland > 0. && prev_depth < 2.0 && old_world.y < row.previous_level && (before.x != 0.0 || before.z != 0.0) {
        let prev_displaced_bed = reflection_bed(old_world.xz);
        if prev_displaced_bed > -1e20 {
            let prev_displaced_depth = max(0.0, row.previous_level - prev_displaced_bed);
            let clearance = min(prev_displaced_depth * 0.48, 0.16);
            let floor_y = min(row.previous_level, prev_displaced_bed + clearance);
            let shallow_w = inland * (1.0 - smoothstep(1.2, 2.0, prev_displaced_depth));
            old_world.y = max(old_world.y, mix(old_world.y, floor_y, shallow_w));
        }
    }
    if horizon {
        old_world = vec3(world.x, row.previous_level, world.z);
    }
    // Crest shifts and the section cache are mutually exclusive. Lend
    // this pair to the two horizon angles inside an overturning section.
    var crest_slope = vec2(0.0);
    if PLUNGING_SURF && use_surf && sea && dot(surf_normal,surf_normal)>1e-8 {
        crest_slope = surf_horizons(index);
    }
    let basin = is_basin(body);
    if !SURF_CACHE_ENABLED && water.crest_now.anchor_gain.w > 0.0 {
        let near = node.contact;
        let contact = near.x;
        let support = crest_support(rest, row.level - row.bed, row.gains.x, water.crest_now, contact);
        let ridge = ridge_at(world.xz, water.crest_now, support);
        crest_map = ridge.derivative;
        let crown = crest_crown(f.displacement.y - wake.x, rest, row, row.level - row.bed, water.crest_now, support, contact, basin);
        crest_slope = crown.y * f.slope.xy;
        if contact > 0. && contact < 1. {
            // The clearance weight is linear in (1 - contact).
            crest_slope -= crown.x * near.yz / (1. - contact);
        }
        world += vec3(ridge.shift.x, crown.x, ridge.shift.y);
    }
    if !SURF_CACHE_ENABLED && has_history && water.crest_before.anchor_gain.w > 0.0 {
        // The hulls move between accepted frames, and so does the band the
        // lift keeps clear round them. Recreate the prior position using the
        // hulls, wake and water level of that frame.
        let contact = prior.w;
        let support = crest_support(rest, row.previous_level - row.bed, row.gains.x, water.crest_before, contact);
        let ridge = ridge_at(old_world.xz, water.crest_before, support);
        let height = old_world.y - row.previous_level - previous_wake_height;
        let crown = crest_crown(height, rest, row, row.previous_level - row.bed, water.crest_before, support, contact, basin);
        old_world += vec3(ridge.shift.x, crown.x, ridge.shift.y);
    }
    var clip=view.view_proj*vec4(world,1.0);clip.z=max(clip.z,0.0000001);
    let current=view.unjittered_view_proj*vec4(world,1.0);
    let previous=view.previous_view_proj*vec4(old_world,1.0);
    // A coarsely drawn crest still carries its breaking-face cue over the
    // foam-window blend. Fade it once the mesh also loses the crest itself.
    let resolved_face = 1.0 - smoothstep(2.0, 16.0, vertex.z);
    if PROJECTED_WATER_FOOTPRINT && !horizon && !(PLUNGING_SURF && dot(surf_normal,surf_normal)>1e-8) {
        // The current field, wake and crest provide a local tangent of the
        // displaced sheet without changing the vertex or its history.
        let map_xz = mat2x2(crest_map.xy, crest_map.yz);
        let xz_x = map_xz * vec2(1.0 + f.slope.z, f.slope.w);
        let xz_z = map_xz * vec2(f.slope.w, 1.0 + f.velocity.w);
        let up = f.slope.xy + wake.yz + crest_slope;
        tangent_x = vec3(xz_x.x, up.x, xz_x.y);
        tangent_z = vec3(xz_z.x, up.y, xz_z.y);
    }
