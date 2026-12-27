fn spray_seconds() -> f32 { return foam_settings.hold.y; }
fn spray_parameters() -> vec4f {
    return vec4f(foam_settings.hold.y, bitcast<f32>(foam_settings.window.z), foam_settings.time_wind.zw);
}

// Six intervals between adjacent stations. Three follow the high
// edge of the spray, three follow the lower part rolling out with the
// bow. The other lanes still resolve independent drops in the wind.
fn bow_sheet(parcel: SprayParcel, index: u32, vertex: u32, blank: SprayVertex) -> SprayVertex {
    let id = u32(parcel.drift_cover_seed.w - BOW_CODE);
    let lane = id % FAN_COUNT;
    let source = id / FAN_COUNT;
    let at = lane / 2u;
    if at + 1u >= BOW_STATIONS || source >= foam_settings.banks.z { return blank; }
    let hull = foam_settings.hulls[source];
    if !hull_driven(hull) { return blank; }
    let next = foam_stocks.spray[index + 2u];
    if next.drift_cover_seed.w != parcel.drift_cover_seed.w + 2. ||
       next.origin_time.w != parcel.origin_time.w { return blank; }
    // A replacement body can reuse the bank on a held frame. Reject
    // an implausible jump for the entire strip, never one triangle tip.
    let bow = bow_section(hull, lane);
    let anchor = bow.point;
    let age = foam_settings.hold.y - parcel.origin_time.w;
    let predicted = parcel.origin_time.xz + bow.velocity * age;
    if distance(anchor, predicted) > hull.extent_rate.y { return blank; }
    let corner = array(vec2(0.,0.), vec2(1.,0.), vec2(0.,1.),
        vec2(0.,1.), vec2(1.,0.), vec2(1.,1.))[vertex % 6u];
    let span = (f32(at) + corner.x) / f32(BOW_STATIONS - 1u);
    let low = vertex < 18u;
    let t = array(0., 0.27, 0.56, 1.)[(vertex / 6u) % 3u + u32(corner.y)];
    let adjacent = bow_section(hull, lane + 2u);
    let start = mix(anchor, adjacent.point, corner.x);
    let level = mix(parcel.origin_time.y, next.origin_time.y, corner.x);
    let velocity = mix(parcel.drift_cover_seed.xyz, next.drift_cover_seed.xyz, corner.x);
    var drift = velocity.xy;
    var lift = velocity.z;
    if low {
        // Turn part of the upward head outwards. Tangential flow
        // is unchanged and both arcs have the same squared speed.
        let normal = mix(bow.normal, adjacent.normal, corner.x);
        let outflow = dot(drift, normal);
        let lateral = sqrt(outflow * outflow + 0.40 * lift * lift);
        drift += normal * (lateral - outflow);
        lift *= sqrt(0.60);
    }
    let release = mix(bow.velocity, adjacent.velocity, corner.x);
    let air = release + drift - foam_settings.time_wind.zw;
    let connected = bow_breakup(air, lift);
    let seconds = min(connected, 2. * lift / 9.81) * t;
    let xz = start + drift * seconds;
    let y = level + seconds * (lift - 4.905 * seconds);
    let p = vec3(xz.x, y, xz.y);
    // A connected triangle can cross the eye plane. Leave homogeneous
    // clipping to the rasterizer. Replacing just one vertex stretches it.
    let clip = view.view_proj * vec4(p, 1.);
    let strength = smoothstep(0.15, 0.87, velocity.z) * (1. - smoothstep(0.11, 0.98, t))
        * smoothstep(0., select(0.068, 0.14, low), span);
    let side = select(-1., 1., (lane & 1u) != 0u);
    let coord = side * span * hull.extent_rate.x;
    return SprayVertex(clip, vec2(coord, seconds), strength, p, 8.);
}

@vertex fn spray_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> SprayVertex {
    let blank = SprayVertex(vec4(2.0, 2.0, 0.0, 1.0), vec2(0.0), 0.0, vec3(0.0), 0.0);
    let parcel = foam_stocks.spray[instance];
    let seed = parcel.drift_cover_seed.w;
    let cavity = seed >= 192. && seed < 193. && parcel.drift_cover_seed.x < 0.;
    let life = select(spray_life(seed), 2., cavity);
    let age = foam_settings.hold.y - parcel.origin_time.w;
    if age < 0.0 || age >= life { return blank; }
    if seed >= BOW_CODE { return bow_sheet(parcel, instance, vertex, blank); }
    if parcel.drift_cover_seed.z == 0.0 { return blank; }
    if seed >= 256.0 {return spray_fan(parcel,vertex,age,life,blank,0.);}
    if seed >= 192.0 {return impact_vertex(parcel,instance,vertex,age,life,blank);}
    if seed >= 2.0 { return spray_fan(parcel, vertex, age, life, blank, 0.); }
    let progress = age / life;
    let envelope = smoothstep(0.0, 0.12, progress) * (1.0 - smoothstep(0.55, 1.0, progress));
    let coverage = parcel.drift_cover_seed.z * envelope;
    if coverage < 0.01 { return blank; }
    let velocity = parcel.drift_cover_seed.xy;
    let drift = velocity * age;
    let rise = 0.18 + age * (5.0 - 2.2 * age);
    let world = parcel.origin_time.xyz + vec3(drift.x, rise, drift.y);
    var clip = view.view_proj * vec4(world, 1.0);
    if clip.w <= 0.1 { return blank; }
    let corner = array(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0),
        vec2(-1.0, 1.0), vec2(1.0, -1.0), vec2(1.0, 1.0))[vertex];
    let along = normalize(velocity + vec2(0.00001));
    let tip = view.view_proj * vec4(world + vec3(along.x, 0.29, along.y), 1.0);
    let projected = tip.xy / max(0.1, tip.w) - clip.xy / clip.w;
    let axis = projected / max(0.0001, length(projected));
    let normal = vec2(-axis.y, axis.x);
    let half_angle = min(vec2(0.025, 0.009), vec2(1.55, 0.55) *
        (0.30 + 0.55 * progress) / clip.w);
    let ndc = corner.x * half_angle.x * axis + corner.y * half_angle.y * normal;
    clip = vec4(clip.xy + ndc * clip.w, clip.zw);
    return SprayVertex(clip, corner, coverage, world, seed);
}
