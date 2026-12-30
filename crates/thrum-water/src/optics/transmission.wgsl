            if !dry_ice_low && (!low_trace || low_gale_fade > 0.0) {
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
