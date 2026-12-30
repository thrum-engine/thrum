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
                    var sides: array<GatherHit, 2>;
                    for (var i = 0u; i < 2u; i++) {
                        sides[i] = unseen_bed(uv, select(-1., 1., i == 1u), world.y);
                    }
                    let lhs = sides[0];
                    let rhs = sides[1];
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
            } else
