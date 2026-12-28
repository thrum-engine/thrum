    var lace: f32;
    if sheets && all(row.current == vec2(0.0)) {
        lace = swash_cover(stocks,material,clamp(face,0.,1.),grain,plume);
    } else {
        let weight = select(0., smoothstep(0.38, 0.96, open_gale) * (1. - wet), all(row.current == vec2(0.0)));
        lace = 0.;
        if weight < 1. { lace = carried_lace(stocks, point.xz, row.current, footprint); }
        if weight > 0. {
            // In a breaking sea the transported stocks are already
            // coverage fractions. Resolve clusters on the moving
            // surface, with a second, deeper population of bubbles.
            var relief = vec4(0.);
            let area = clamp(stocks.y + stocks.z, 0., 1.);
            var foam = area;
            if area > 0.0001 {
                foam = wake_patch(0.55 * rest, area, 0.55 * footprint, &relief);
            }
            lace = mix(lace, foam, weight);
            *grain += weight * relief;
            if air > 0.0001 {
                // Fade the occupied area before deriving the local
                // density. Interpolating their reciprocals separately
                // produces a bright seam at the edge of a bubble bank.
                let fraction = plume_area(air, weight);
                let span = footprint * vec4(0.53, 1.53, 4.7, 13.9);
                let weights = sqrt(0.225) * inverseSqrt(vec4(1.) + (7. / 13.) * span * span);
                let gain = inverseSqrt(1. - dot(weights, weights));
                let exposed = plume_coverage(rest, weights, film_quantile(fraction), gain);
                if wet == 0. {
                    *plume = vec2(exposed, 1. / fraction);
                }
            }
        }
    }
