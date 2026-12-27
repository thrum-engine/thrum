    // The lip and its bank also occlude the headwater when seen from
    // below. No upward-facing trial can descend by more than wave_limit.
    // The shallow-bed correction only raises the chosen point.
    let opaque = gather_depth(vec2<u32>(input.clip.xy));
    let sight = input.world - view.camera_xyz_time.xyz;
    let rise = (1.0 - opaque / length(sight)) * abs(sight.y);
    if opaque > 0.0 && rise > wave_limit { discard; }
