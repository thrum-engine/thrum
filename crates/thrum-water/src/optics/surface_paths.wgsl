// A refracted path can miss every object and still project onto
// one in the incident view. Keep the bed's position and interpolate
// its obscured radiance from the nearest clear samples along this row.
// Classification is already in the sign of the captured distance.
fn unseen_bed(uv: vec2<f32>, direction: f32, surface: f32) -> GatherHit {
    var offset = direction * view_aux.viewport_inv_viewport.z * max(2., f32(optics.trace_budget.y));
    for (var trial = 0u; trial < 8u; trial++) {
        let probe = uv + vec2(offset,0.);
        if probe.x < 0. || probe.x >= 1. { break; }
        var hit = gather_probe(probe);
        if !hit.registered && hit.distance > 0. {
            hit.point = gather_point(hit.pixel,hit.distance);
            if hit.point.y <= surface + 0.005 {
                hit.edge = abs(offset);
                return hit;
            }
        }
        offset *= 2.;
    }
    return empty_hit();
}

fn water_optical_paths(
    row: SurfaceRow, world: vec3<f32>, pixel: vec2<u32>, n: vec3<f32>, v: vec3<f32>,
    covariance: vec3<f32>, sky: vec3<f32>, fresnel: f32, hollow_surface: bool, body_slot: u32, bent_n:vec3f,
) -> OpticalPaths {
    let mask = optics_mask(pixel);
    let reach = optics.reach_slope_scene.x;
    let slope_limit = optics.reach_slope_scene.y;
    let slope_weight = smoothstep(slope_limit, mix(slope_limit, 1.0, 0.44), n.y);
    let reflected_ray = reflect(-v, n);
    let refracted_ray = refract(-v, n, 1.0 / 1.333);
    let depth = max(0.0, world.y - row.bed);
    let mirror = mirror_slot(row.level, hollow_surface);
    var mirror_weight = 0.0;
    if mirror >= 0 {
        mirror_weight = mirror_surface_weight(mirror, row.level, hollow_surface,length(world-view.camera_xyz_time.xyz));
        if PLUNGING_SURF {
            // A level reflection plane has no valid projection on a hanging lip.
            mirror_weight *= smoothstep(0.52, 0.94, n.y) * smoothstep(0.0, 0.10, reflected_ray.y);
        }
    }
    let variance = max(0.0, covariance.x + covariance.z);
    let rough_limit = optics.downwelling_mirror.w;
    var still = 1.0 - smoothstep(rough_limit * 0.5, rough_limit, sqrt(variance));
    // Only rough water drops local scene reflection above the grade; calm water
    // keeps its full-coverage planar mirror intact through the mouth and sea.
    let mouth_rough = 1.0 - still;
    let mouth = select(
        0.0,
        mouth_reflection_weight(body_slot, world.xz) * mouth_rough,
        !hollow_surface && mirror >= 0 && mouth_rough > 0.0 && depth > 0.04,
    );
    // With no mirror view drawn where the scene asks for one, the screen
    // trace stands in for it. Like the mirror lookup, it keeps reflecting
    // rippled water: its ray relaxes toward the level reflection as the
    // footprint spans many wave normals, instead of fading at the cutoff.
    // On Low / governor-reduced trace budgets (`<= 16` steps), rough storm
    // chop scrambles coherent screen reflections anyway; fade smoothly on
    // phase-invariant slope `variance` so whole SIMD groups skip the trace
    // cleanly into the filtered sky above `variance >= 0.028`.
    var scene_ray = reflected_ray;
    let surface_distance = length(world - view.camera_xyz_time.xyz);
    let low_trace = optics.trace_budget.x <= 16u;
    let dry_ice_low = low_trace && row.previous_level < -1.0e20;
    let low_wave_rms = select(0.0, length(row.gains * water.heights), low_trace);
    let low_gale_fade = 1.0 - smoothstep(0.16, 0.38, low_wave_rms);
    let low_rough_fade = select(
        1.0,
        (1.0 - smoothstep(0.008, 0.020, variance))
            * low_gale_fade
            * smoothstep(0.035, 0.085, fresnel)
            * (1.0 - smoothstep(100.0, 145.0, surface_distance)),
        low_trace,
    );
    if optics.trace_budget.z != 0u && !hollow_surface {
        still = select(low_rough_fade, 0.0, dry_ice_low);
        if still > 0.0 {
            let rms = sqrt(variance);
            let ripple = smoothstep(0.001, 0.035, max(rms, length(n.xz)));
            let broad = smoothstep(0.045, 0.18, rms * ripple);
            let relaxed = normalize(mix(vec3(0.0, 1.0, 0.0), n, ripple * (1.0 - 0.92 * broad)));
            scene_ray = reflect(-v, relaxed);
        }
    } else {
        still *= select(low_rough_fade, 0.0, dry_ice_low);
    }
    let needs_local = mirror_weight < 1.0 || mouth > 0.0;
    var reflected = empty_hit();
    var through = empty_hit();
    // Only the reflected ray can see a falling film in air.
    let falls = select(0u, mask & optics.shaft_extent.z, FALL_OPTICS);
    if BODY_OPTICS && (mask & GATHER_BODY_MASK) != 0u && (slope_weight > 0.0 || falls != 0u) {
        for (var path = select(1u, 0u, needs_local); path < 2u; path++) {
            let below = path == 1u;
            let hit = trace_sources(world, select(reflected_ray, refracted_ray, below),
                select(reach, optics.extinction_sight.w, below), select(mask, mask & ~falls, below), 0.0).body;
            if below { through = hit; } else { reflected = hit; }
        }
    }
    if PLUNGING_SURF && !hollow_surface { still *= smoothstep(0.25,0.91,n.y); }
    if hollow_surface {
        // A steep ripple can send the single scenery ray along the bed,
        // where it jumps between lit banks and empty depth. Fade the
        // uncertain scenery sample into the filtered environment there.
        still *= slope_weight * smoothstep(0.02, 0.22, reflected_ray.y);
    }
    var body = no_reflection(reach);
    if reflected.distance > 0.0 {
        let along = dot(reflected.point - world, reflected_ray);
        var slope = slope_weight;
        if falls != 0u && fall_coverage(reflected) > 0.018 {
            slope = max(slope, smoothstep(0.70, 0.98, n.y));
        }
        let weight = reflected.edge * slope * reach_weight(along, reach);
        body = ReflectionLayer(reflected, along, weight);
    }
    var scene = no_reflection(reach);
    if needs_local && SCENE_REFLECTION && optics.reach_slope_scene.z != 0.0 && still > 0.0 && scene_ray.y > 0.0 {
        scene = scene_reflection(world, scene_ray, reach, still, body, low_trace);
    }
    // Compose from far to near. A tie keeps the scene in front.
    var outgoing = sky;
    for (var i = 0u; i < 2u; i++) {
        var layer = scene;
        if (body.along < scene.along) == (i == 1u) { layer = body; }
        outgoing = reflect_layer(layer, outgoing, fresnel);
    }

    var mirror_coverage = 0.0;
    if mirror >= 0 {
        let light = mirror_light(mirror, world, n, covariance, depth, 0.25);
        var reflected_light = sky * (1.0 - light.a) + fresnel * light.rgb;
        if mouth > 0.0 && light.a > 0.0 {
            let luma = vec3(0.2126, 0.7152, 0.0722);
            let local_luma = dot(outgoing, luma);
            let deficit = max(0.0, local_luma - dot(reflected_light, luma));
            if deficit > 0.0 {
                // Keep local reflected light where the flat receiver plane
                // overstates the graded surface's loss of sky. Add its actual
                // colour, not neutral glare. Fade out at the thin sheet
                // edge so this does not brighten the separate shore film.
                let interior = smoothstep(0.04, 0.24, depth);
                let share = mouth * interior * 0.94 * deficit / max(local_luma, 0.00001);
                reflected_light += outgoing * share;
            }
        }
        let blend_weight = mirror_weight * mirror_weight * (3.0 - 2.0 * mirror_weight);
        outgoing = mix(outgoing, reflected_light, blend_weight);
        mirror_coverage = light.a * blend_weight;
    }

    var edge_depth = depth;
    var straight = empty_hit();
    let allow_ground_overlap = hollow_surface || is_basin(body_slot);
    if SEE_THROUGH_WATER && (mask & (GATHER_SHALLOW | GATHER_BODY_MASK)) != 0u {
        let sample = gather_at(optics_uv(pixel));
        // Contact is measured on the incident pixel, including a hull.
        // A thin film can end before the first refracted trace interval.
        // Treating that miss as deep water paints an opaque border round
        // a wet deck. On the shallow tiled bed an entire patch of ground
        // can lie inside the padded box of a grounded float. Keep the
        // incident sample there as fallback when the body ray misses.
        if sample.distance > 0.0 && sample.point.y <= world.y + 0.005 {
            let path = sample.distance - surface_distance;
            if path >= -0.0001 {
                edge_depth = min(edge_depth, max(0.0, path));
                if path > 0.0 && (allow_ground_overlap || !registered_source(sample)) { straight = sample; }
            }
        }
    }
    let column_length = depth / max(0.08, -refracted_ray.y);
    var thickness = column_length;
    var descent = depth;
    var behind = vec3(0.0);
    var moved = empty_hit();
    var other = empty_hit();
    var share = 0.;
    let body_hit = through.distance > 0.0;
    if SEE_THROUGH_WATER && !body_hit && (mask & GATHER_SHALLOW) != 0u
        && depth < optics.extinction_sight.w {
        if straight.distance > 0.0 {
            through=straight;
