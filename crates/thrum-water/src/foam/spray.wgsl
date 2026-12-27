// One short-lived parcel per four-metre world cell in a 128 m window.
// The wrapped index keeps a cell's parcel in place when the camera moves.
@compute @workgroup_size(8, 8)
fn emit_crest_spray(@builtin(global_invocation_id) id: vec3<u32>) {
    let spacing = 4.0;
    let centre = vec2<i32>(floor(foam_settings.camera.xy / spacing));
    let cell = centre + vec2<i32>(id.xy) - i32(SPRAY_SIDE / 2u);
    let wrapped = bitcast<vec2<u32>>(cell) & vec2(SPRAY_SIDE - 1u);
    let slot = wrapped.y * SPRAY_SIDE + wrapped.x;
    let time = foam_settings.hold.y;
    // Keep an old burst anchored to its launch, but let each renewal
    // sample another point of the four-metre cell as the crest passes.
    let key = vec2<f32>(cell) + floor(11.0 * time) * vec2(0.73, 0.39);
    let seed = noise_hash(key);
    let point = spacing * (vec2<f32>(cell) + vec2(seed, noise_hash(key + 17.0)));
    let old = foam_stocks.spray[slot];
    if old.drift_cover_seed.z > 0.0 && time - old.origin_time.w < spray_life(old.drift_cover_seed.w) &&
        distance(old.origin_time.xz, point) < 16.0 {
        return;
    }

    let shape = water.crest_now;
    let wind = foam_settings.time_wind.zw;
    let storm = smoothstep(12.0, 18.5, length(wind));
    let dt = foam_settings.time_wind.x;
    let roll = noise_hash(vec2<f32>(cell) + floor(67.0 * time) * vec2(0.593, 0.313));
    if shape.anchor_gain.w == 0.0 || storm == 0.0 || roll >= 7.0 * dt * storm { return; }
    let row = map_sample(point);
    if row.body == NO_BODY { return; }
    let depth = select(1e30, row.row.water.x - row.bed, row.has_bed);
    let gains = limit_gains(row.row.gains, depth, water.heights, map.swash.x, map.origin_spacing_margin.w);
    let offshore = crest_weight(point, depth, gains.x, shape);
    if offshore < 0.22 { return; }
    let fresh = foam_endpoint(point, 1u, vec4(0.0)).stocks.y;
    if fresh < 0.035 { return; }
    let wave = foam_wave(point, gains, 0.5);
    let displaced = point + wave.horizontal;
    // Keep launch sites off the same hulls the drawn crest clears.
    let support = offshore * (1. - crest_contact(displaced, shape).x);
    if support < 0.22 { return; }
    let d = wave.differential;
    let ridge = ridge_at(displaced, shape, support);
    let a = ridge.derivative;
    let compression = (d.x * d.z - d.y * d.y) * (a.x * a.z - a.y * a.y);
    let height = smoothstep(0.21, 0.67, wave.height / max(water.scatter.w, 0.01));
    let breaking = (1.0 - smoothstep(0.51, 0.89, compression)) * height;
    let cover = storm * breaking * smoothstep(0.035, 0.21, fresh);
    if cover < 0.08 { return; }

    let lift = support * swell_rise(wave.height, shape).x;
    let position = displaced + ridge.shift;
    let launch = vec3(position.x, row.row.water.x + wave.height + lift, position.y);
    // The advancing lip throws some of its head upward. Inherit
    // orbital and current velocity before the wind sorts the spray.
    let release = sqrt(2. * 9.81 * (lift + 0.35 * max(0., wave.height))) * sqrt(breaking);
    let up = max(0., wave.velocity.y + 0.82 * release);
    if up < 0.5 {return;}
    let heading = wind / max(0.01, length(wind));
    let forward = wave.velocity.xz + row.row.water.yz + 0.57 * release * heading;
    let code = 64. + min(63., round(4.*up)) + min(0.9999, seed);
    foam_stocks.spray[slot] = SprayParcel(vec4(launch, time), vec4(forward, cover, code));
}
