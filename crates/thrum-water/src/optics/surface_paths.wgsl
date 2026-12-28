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
            let hit = trace_bodies(world, select(reflected_ray, refracted_ray, below),
                select(reach, optics.extinction_sight.w, below), select(mask, mask & ~falls, below), 0.0);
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
        if low_trace {
            // On Preset::Low, march the depth pyramid directly without `bank_crossing` (31 bed
            // lookups) or `nearby_bank` (64 search taps), reaching far valley hills cleanly.
            let limit = select(min(reach, 135.0), body.along, body.weight >= 1.0);
            if limit > 0.06 {
                let hit = trace(
                    world, scene_ray, vec2(0.06, limit),
                    OpticsBody(vec4(0.0), vec4(0.0)), false, vec2(0.0), 0.0,
                );
                if hit.distance > 0.0 {
                    let along = dot(hit.point - world, scene_ray);
                    let uv_hit = optics_uv(hit.pixel);
                    let margin = min(uv_hit, 1.0 - uv_hit);
                    let border = smoothstep(0.0, 0.016, margin.y);
                    let weight = still * reach_weight(along, limit) * border * hit.edge;
                    scene = ReflectionLayer(hit, along, weight);
                }
            }
        } else {
            scene = scene_reflection(world, scene_ray, reach, still, body);
        }
    }
    var outgoing: vec3<f32>;
    if body.along < scene.along {
        outgoing = reflect_layer(body, reflect_layer(scene, sky, fresnel), fresnel);
    } else {
        outgoing = reflect_layer(scene, reflect_layer(body, sky, fresnel), fresnel);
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
            if is_basin(body_slot) && !dry_ice_low && depth > 0. {
                // In a basin a shallow floor can lie within the padded
                // bounds of a grounded body. Seek the floor on the same
                // Snell ray as the submerged part of the body.
                let at = world + refracted_ray*column_length;
                let local = reflection_bed(at.xz);
                let distance = (world.y - local) / max(0.08, -refracted_ray.y);
                let floor_point = world + refracted_ray * clamp(distance, 0.25*column_length, 2.*column_length);
                let incident_uv = optics_uv(pixel);
                let delta = optics_project(floor_point).xy - incident_uv;
                // Limit travel to 60% of the remaining frame. The old
                // edge approached zero sample spacing and dragged the
                // last row of the bed down the entire foreground.
                let room = select(incident_uv, vec2(1.) - incident_uv, delta > vec2(0.));
                let span = abs(delta) / max(room, vec2(1.e-6));
                let edge = max(0., 1. - 0.30 / max(0.30, max(span.x, span.y)));
                let uv = incident_uv + delta * (1. - edge*edge);
                var candidate = gather_at(uv);
                if candidate.registered && candidate.point.y > reflection_bed(candidate.point.xz) + 0.012 {
                    let lhs = unseen_bed(uv,-1.,world.y);
                    let rhs = unseen_bed(uv, 1.,world.y);
                    candidate = lhs;
                    if lhs.distance <= 0. {
                        candidate = rhs;
                    } else if rhs.distance > 0. {
                        other = rhs;
                        share = lhs.edge / (lhs.edge + rhs.edge);
                        candidate.point = mix(lhs.point,rhs.point,share);
                    }
                }
                if candidate.distance > 0. && candidate.point.y <= world.y + 0.005 {
                    moved = candidate;
                    moved.edge = 1.;
                }
            } else if !dry_ice_low && (!low_trace || low_gale_fade > 0.0) {
                // Keep the gathered perspective as the reference for a plane.
                // Move the lookup by the change of the intersection of two
                // Snell rays with the local bottom. A normal tilted to +X
                // bends light travelling into the water toward -X.
                let flat = refract(-v, vec3(0.,1.,0.), 1.0/1.333);
                let d=max(0.0,world.y-straight.point.y);
                let bent_ray=refract(-v,bent_n,1.0/1.333);
                let down=-bent_ray.y;
                let bent=bent_ray.xz/max(0.1,down);
                var straight_slope = flat.xz/max(0.1,-flat.y);
                if hollow_surface {
                    // In shallow water the submerged part of a post is
                    // displaced even by an undisturbed free surface.
                    straight_slope = mix(straight_slope,-v.xz/max(0.1,v.y),smoothstep(0.12,0.42,v.y));
                }
                let delta=bent-straight_slope;
                let shift=d*delta*smoothstep(0.12,0.54,down);
                let uv=optics_project(straight.point + vec3(shift.x,0.,shift.y)).xy;
                let candidate=gather_at(uv);
                if candidate.distance>surface_distance && candidate.point.y<=world.y+0.005 &&
                    (allow_ground_overlap || !registered_source(candidate)) {
                    moved=candidate;
                    // The displacement at the bottom may land on the side
                    // of a post much nearer the surface. Project the same
                    // ray to that depth before taking anything from the post.
                    let y=world.y-candidate.point.y;
                    let gap=abs(d-y);
                    if optics.trace_budget.y!=1u {
                        moved.edge*=1.-smoothstep(0.02,0.18,gap);
                    } else if gap>0.02 && d>0.001 && v.y>0.01 && y>0.0 {
                        let end=straight.point+vec3(shift.x,0.,shift.y);
                        let retry=gather_at(optics_project(world+(end-world)*(y/d)).xy);
                        if retry.distance>surface_distance && retry.point.y<=world.y+0.005
                            && (allow_ground_overlap || !registered_source(retry)) {
                            let error=abs(retry.point.y-candidate.point.y);
                            let support=1.-smoothstep(0.25,0.75,error/gap);
                            if y<d {
                                moved.edge*=support;
                            } else {
                                moved=retry;
                                moved.edge*=support;
                            }
                        } else { moved.edge=0.; }
                    }
                }
            }
        }
    }
    let gale_wind = smoothstep(8.5, 16.0, weather_wind_speed());
    // Strong gales churn shallow sediment and micro-bubbles into the water column,
    // raising absorption and bulk in-scatter while keeping calm water (`<= 8.5 m/s`) exact.
    let gale_floor = select(0.0, min(max(0.0, row.level - row.bed), 0.45), !body_hit && !hollow_surface);
    let gale_c = gale_wind * vec3(3.4, 2.8, 2.5);
    let gale_k = gale_wind * vec3(2.2, 1.8, 1.6);
    var bed_support = 1.0;
    if through.distance > 0.0 {
        let raw_thick = length(through.point - world);
        let raw_down = max(0.0, world.y - through.point.y);
        thickness = raw_thick;
        var down = raw_down;
        if !body_hit && !hollow_surface {
            // Bound grazing overshoot across a very shallow sill (`< 0.55 m`) while preserving
            // full path attenuation across deeper basins so distant sunlit slopes never blaze
            // through deep lake water.
            let sill_clamp = 1.0 - smoothstep(0.25, 0.55, depth);
            thickness = mix(raw_thick, min(raw_thick, column_length), sill_clamp);
            down = mix(max(raw_down, depth), min(raw_down, depth), sill_clamp);
        }
        descent = down;
        if body_hit { edge_depth = min(edge_depth, down); }
        behind = hit_light(through) * exp(-optics.downwelling_mirror.xyz * down - gale_k * max(down, gale_floor));
        if moved.distance > 0.0 && any(moved.pixel != through.pixel) {
            let weight=moved.edge;
            let raw_moved_thick = length(moved.point - world);
            let raw_moved_down = max(0.0, world.y - moved.point.y);
            var moved_thick = raw_moved_thick;
            var moved_down = raw_moved_down;
            if !body_hit && !hollow_surface {
                let sill_clamp = 1.0 - smoothstep(0.25, 0.55, depth);
                moved_thick = mix(raw_moved_thick, min(raw_moved_thick, column_length), sill_clamp);
                moved_down = mix(max(raw_moved_down, depth), min(raw_moved_down, depth), sill_clamp);
            }
            var source = hit_light(moved);
            if share > 0. { source = mix(source,hit_light(other),share); }
            let moved_light = source * exp(-optics.downwelling_mirror.xyz * moved_down - gale_k * max(moved_down, gale_floor));
            behind = mix(behind, moved_light, weight);
            thickness = mix(thickness, moved_thick, weight);
            descent = mix(descent, moved_down, weight);
        }
        if !body_hit && !hollow_surface {
            // The gathered riverbed is shaded as dry diffuse ground. For
            // the first return from submerged grains the escaping radiance
            // scales as (n_air / n_water)^2, even under a millimetre of
            // clear water. Fresnel already splits energy at the surface.
            // Apply full n^2 scaling across rivers and surveyed lake basins, and
            // blend smoothly across river-to-sea joins so ownership boundaries
            // never create a hard 44% optical brightness step.
            let river_refract = select(river_bed_weight(world.xz, row), 1.0, is_basin(body_slot));
            if river_refract > 0.0 {
                behind *= mix(1.0, 1.0 / (1.333 * 1.333), river_refract);
            }
            // Across a wave the incident pixel can see through a crest
            // to dry ground. Ease out the bed and its optical path together
            // as that ray goes level, ending at the gather's 5 mm limit.
            // Both hits are on the incident ray. Subtracting separately
            // unprojected heights loses the drop in a distant, narrow view.
            let run = max(0.0, straight.distance - surface_distance);
            bed_support = smoothstep(-0.005, 0.08 * run, v.y * run);
            if !PLUNGING_SURF {
                behind *= bed_support;
                thickness = mix(column_length, thickness, bed_support);
                descent = mix(depth, descent, bed_support);
            }
        }
    }
    let turbid_thick = max(thickness, gale_floor / max(0.25, -refracted_ray.y));
    var transmission = exp(-optics.extinction_sight.xyz * thickness - gale_c * turbid_thick);
    let c = optics.extinction_sight.xyz + gale_c;
    let k = optics.downwelling_mirror.xyz + gale_k;
    let slope = min(1.0, descent / max(thickness, 1e-6));
    var scatter = column_scatter(
        c,
        k,
        slope,
        transmission,
        exp(-optics.downwelling_mirror.xyz * descent - gale_k * max(descent, gale_floor)),
    );
    if PLUNGING_SURF && !body_hit {
        // The shallow gather represents the bed along the incident view.
        // On a steep face the transmitted ray can run horizontally through
        // the crest, or return to air. A missing or unrelated bed sample
        // cannot attenuate the deep-water in-scatter as a near black object.
        let downward = smoothstep(0.03,0.50,-refracted_ray.y);
        // The incident sample is at this raster pixel, including the
        // first and last rows. Only the displaced lookup can leave the
        // image. Its border weight has already returned to this sample.
        // A distant opaque hit disappears at the incident horizon.
        // Give that part of the footprint the same deep column along
        // the refracted ray on both sides of the horizon.
        let sight = optics.extinction_sight.w;
        let near = 1.0 - smoothstep(0.5 * sight, sight, thickness);
        let footprint = smoothstep(0.12,0.82,n.y) * downward * near * bed_support * f32(through.distance>0.0);
        let deep = column_scatter(c, k, max(0.08,-refracted_ray.y), vec3(0.), vec3(0.));
        transmission *= footprint;
        scatter = mix(deep, scatter, footprint);
    }
    let bed_depth = select(0., descent, !body_hit && through.distance > 0.);
    return OpticalPaths(outgoing, behind, transmission, scatter, edge_depth, bed_depth, mirror_coverage, mirror);
}
