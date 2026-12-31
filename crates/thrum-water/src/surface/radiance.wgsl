    var light=paths.reflected;
    // Deep-water in-scatter, driven only by the shared hemispherical irradiance.
    let low_sun = 1.0 - smoothstep(0.14, 0.46, l.y);
    var transmitted=(incident*water.scatter.rgb/3.14159265)*paths.scatter;
    if OPTICS_ENABLED {
        var bed = paths.behind;
        // Projected caustics already followed the interaction wave onto
        // the receiver. Only use the local estimate without that pass.
        if !BED_CAUSTICS && paths.bed_depth > 0. && any(beam_spread != vec2(0.)) {
            // The gather already contains the light on the ground. Apply
            // just the change in direct sunlight over the submerged path.
            // Parallel rays spreading over two axes cover (1 + D/2)^2
            // times the original area. Continue the converging side
            // smoothly through the focus with finite peak irradiance.
            let dilation = beam_spread.x * paths.bed_depth;
            let stretch = 1. + 0.5 * max(0., dilation);
            let flux = 1. / (stretch*stretch) - tanh(min(0., dilation));
            let varied = (l.y + beam_spread.y) * flux;
            let sky_and_sun = sky_light + incident_beam * l.y;
            bed += bed * (varied - l.y) * incident_beam / max(vec3(0.0001), sky_and_sun);
        }
        transmitted+=paths.transmission*bed;
    }
    // A view through the lip sees only the bubbles up to the exit.
    // Use this same air layer on either background (sea or barrel).
    var sheet_ray:vec3<f32>;
    var wall:Wall;
    var limit=64.*AIR_SCALE;
    if PLUNGING_SURF && OPTICS_ENABLED && use_sheet_normal && h.support>0. {
        sheet_ray=refract(-v,n,1./1.333);
        wall=first_wall(h,sheet_ray,-1.);
        limit=mix(limit,wall.travel,wall.weight);
    }
    var bubbles=vec4(0.);
    if FOAM_ENABLED && whitewater.x>0.0 {
        let ray = refract(-v, n, 1. / 1.333);
        let downward = max(0.08, -ray.y);
        // The lens uses the same stock, radius and rise distance. Stop
        // at the bed or an intervening solid when the layer is shallow.
        let depth = min(limit,select(64. * AIR_SCALE, max(0., paths.edge_depth), OPTICS_ENABLED));
        let filling = 1. - exp(-depth / (2. * AIR_SCALE));
        let tau = AIR_OPACITY * whitewater.x * plume.y * filling * (2. - filling);
        // For a thin sheet the mean scattering depth approaches half
        // its thickness. In a long column it approaches one scale height.
        // In dense plumes most returning light comes from shallower paths.
        let mean = AIR_SCALE * filling / (1. + tau);
        let loss = exp(-column_loss(downward) * mean);
        let cloud = incident * loss / 3.14159265;
        bubbles=vec4(cloud,plume.x*bubble_return(tau));
        transmitted = mix(transmitted, cloud, bubbles.w);
    }
    light+=(1.0-fresnel)*transmitted;
    // Height in RMS-wave units and horizontal compression locate the thin
    // crest. Its extra in-scatter is bounded and uses the same lent irradiance
    // as the body; no independent light, pattern, or geometric sharpening.
    let relief=max(0.,input.world.y-row.level);
    let crest_height=relief/max(water.scatter.w,0.001);
    var crest=1.0-exp(-crest_height*max(0.0,1.0-determinant));
    if hollow_surface {
        // Interaction waves displace vertically and do not contribute to
        // the horizontal Jacobian. Use their resolved positive relief for
        // the shallow crest's broad in-scatter at grazing light.
        crest += 0.42 * low_sun * smoothstep(0.0003, 0.003, wake.x);
    }
    crest = max(crest, 1. - exp(-interaction_compression));
    // Compression is dimensionless. A centimetre of chop over a
    // sheltered reach may be many wind-wave standard deviations high,
    // yet only a short segment of the viewing ray traverses that crest.
    // Bound the extra scattering by extinction on the actual relief,
    // and by the gathered path if a rock intercepts the ray first.
    var fraction=vec3(1.);
    if OPTICS_ENABLED && input.body!=0u && !hollow_surface && crest>0. {
        let ray=refract(-v,n,1./1.333);
        let distance=relief/max(0.1,abs(ray.y));
        fraction=1.-max(paths.transmission,sheet_transmission(distance));
    }
    let crest_light=(1.-fresnel)*fraction*crest;
    light+=incident*water.scatter.rgb*crest_light;
    // The Sun lights the crest even when the profile has no gathered optics.
    let fwd1 = max(dot(l, -v), 0.0);
    let fwd2 = fwd1 * fwd1;
    let fwd4 = fwd2 * fwd2;
    let forward = fwd4 * fwd4;
    light += crest_light * sunlight * vec3(0.024, 0.11, 0.088) * (forward * low_sun);
