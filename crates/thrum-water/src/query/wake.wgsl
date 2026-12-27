        let wake_offset = min(point.carry.y, 0.0);
        // Same disk as static_dent::filtered. Each of six points on the
        // ring has half the centre weight. This integrates the disk's
        // second and fourth moments and has no preferred axis to order 5.
        let cell = 0.25;
        let ring = 0.816496581 * sqrt(max(0., point.radius*point.radius - cell*cell));
        let directions = array<vec2f,4>(vec2f(0.), vec2f(1.,0.),
            vec2f(0.5,0.866025404), vec2f(-0.5,0.866025404));
        let count = select(1u,7u,ring>0.);
        var orbital = vec2f(0.);
        out.wake = vec4f(0.);
        for (var j=0u; j<count; j++) {
            let axis = select(j, j-3u, j>3u);
            let p = point.position + select(ring,-ring,j>3u)*directions[axis];
            let weight = select(1.,2.,j==0u);
            out.wake += weight * wake_at(p,wake_offset);
            orbital += weight * wake_velocity(p,wake_offset);
        }
        let norm = select(0.5,0.125,count>1u);
        orbital *= norm;
        out.wake = norm*out.wake + point.dent;
        out.wake.x += max(point.carry.y, 0.0) * out.wake.w;
        velocity += vec3(orbital.x, 0.0, orbital.y);
        if any(out.wake != vec4(0.0)) || any(orbital != vec2(0.0)) { out.body_flags.w |= 16u; }
