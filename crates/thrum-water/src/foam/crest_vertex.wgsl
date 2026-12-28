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

// The first sublane traces a connected splash between neighbouring
// contacts. The remaining sublanes carry the detached spray and mist.
fn splash_sheet(first: SprayParcel, index: u32, base: u32, vertex: u32, blank: SprayVertex) -> SprayVertex {
    let mask = u32(FOAM_SIDE - 1);
    let next = foam_stocks.spray[base + ((index - base + 1u) & mask)];
    if next.drift_cover_seed.w < 384. || next.drift_cover_seed.w >= BOW_FAN {
        return blank;
    }
    let segment = next.origin_time.xz - first.origin_time.xz;
    let width = length(segment);
    let feeding = spray_parameters().y;
    if width < 1e-5 || width > 1.5 * FOAM_SPACING[0] || feeding <= 0. ||
       abs(first.origin_time.w - next.origin_time.w) > feeding { return blank; }
    let corner = array(vec2(0.,0.), vec2(1.,0.), vec2(0.,1.),
        vec2(0.,1.), vec2(1.,0.), vec2(1.,1.))[vertex % 6u];
    let section = (f32(vertex / 6u) + corner.y) / 6.;
    let start = mix(first.origin_time, next.origin_time, corner.x);
    let source = mix(first.drift_cover_seed, next.drift_cover_seed, corner.x);
    let side = dot(start.xz, segment / width);
    let age = max(0., spray_seconds() - start.w);
    let normal = (floor(source.w) - 384.) * 0.25;
    let plane = length(source.xy);
    let speed = length(vec2(plane,normal));
    let forward = source.xy / max(plane, 0.001);
    // Successive releases emerge from a moving point of impact.
    // Reorient the incident speed without increasing its energy.
    let fraction = fract(source.w);
    let tilt = 0.82 + 0.48 * fraction + 0.29 * foam_noise(vec2(1.7 * side, 4.3));
    let angle = min(1.57079633, tilt * atan2(normal, max(0.001,plane)));
    let lift = speed * sin(angle);
    let detach = feeding * (0.72 + 0.28 * fraction);
    let flight = min(age, detach) * section;
    let release = age - flight;
    let xz = start.xz + 0.5 * source.xy * release + forward * (speed * cos(angle) * flight);
    let y = start.y + flight * (lift - 4.905 * flight);
    let p = vec3(xz.x, y, xz.y);
    let opacity = smoothstep(0.0,0.55,source.z) * smoothstep(0.,0.15,age/feeding)
        * (1.-smoothstep(0.13,1.,release/feeding)) * (1.-smoothstep(0.91,1.42,age/detach));
    return SprayVertex(view.view_proj * vec4(p,1.), vec2(1.83 * side,section),opacity,p,10.);
}

@vertex fn spray_vertex(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> SprayVertex {
    let blank = SprayVertex(vec4(2.0, 2.0, 0.0, 1.0), vec2(0.0), 0.0, vec3(0.0), 0.0);
    var parcel = foam_stocks.spray[instance];
    let seed = parcel.drift_cover_seed.w;
    let impact = seed >= 192. && seed < 256.;
    if impact && instance % FAN_COUNT == 0u {
        parcel = foam_stocks.spray[instance + 1u];
    }
    let cavity = seed >= 192. && seed < 193. && parcel.drift_cover_seed.x < 0.;
    let life = select(spray_life(seed), 2., cavity);
    let age = foam_settings.hold.y - parcel.origin_time.w;
    if age < 0.0 || age >= life { return blank; }
    if seed >= BOW_CODE { return bow_sheet(parcel, instance, vertex, blank); }
    if parcel.drift_cover_seed.z == 0.0 { return blank; }
    if impact {
        let travel=foam_stocks.spray[instance-instance%FAN_COUNT].origin_time;
        return impact_vertex(parcel, travel, instance, vertex, age, blank);
    }
    if seed >= 384. && seed < BOW_FAN {
        let start = RIM_START + RIM_SAMPLES * u32(FOAM_SIDE);
        if instance >= start && instance < start + u32(FOAM_SIDE) {
            return splash_sheet(parcel, instance, start, vertex, blank);
        }
    }
    return spray_fan(parcel, vertex, age, life, blank);
}
