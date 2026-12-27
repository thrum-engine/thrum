    // The body query inverts only the long wave. Sample the short waves
    // at that displaced point inside a hull and taper their horizontal
    // drift back in across the same shoulder as the wind crest.
    var contact = vec3(0.);
    if !SURF_CACHE_ENABLED {
        contact = crest_contact(point + f.displacement.xz, water.crest_now);
    }
    let shift = contact.x * f.displacement.xz;
    var chop = motion;
    chop.departure += shift;
    chop.second += shift;
    let drift = 1. - contact.x;
    let stretch = contact.x * mat2x2(f.slope.zw, vec2(f.slope.w, f.velocity.w));
    for(var band=0u;band<3u;band++) {
        let fade=1.0-smoothstep(water.lengths[band]/128.0,water.lengths[band]/32.0,spacing);
        let gain = row.gains[band+1u]*fade;
        if gain > 0.0 && water.heights[band+1u] > 0.0 {
            var local = transported_field(chop, band);
            local.displacement *= vec4(drift, 1., drift, 1.);
            local.slope = vec4(local.slope.xy + stretch * local.slope.xy, drift * local.slope.zw);
            local.velocity *= vec4(drift, 1., drift, drift);
            f = add_field(f, local, gain);
        }
    }
