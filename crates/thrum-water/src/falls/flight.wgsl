// The column's path is already swept. Restrict its lateral fan on
// the rock side of a graze, leaving spray on the open side free.
fn rock_push(code: f32, delta: vec3f, radius: f32) -> vec3f {
    if code == 0.0 { return vec3f(0.0); }
    let bits = u32(code);
    let xyz = (vec3u(bits) >> vec3u(0, 6, 12)) & vec3u(63);
    let n = normalize(vec3f(xyz) - vec3f(31.5));
    let d = f32(bits >> 18u) * (0.36 / 63.0);
    // Allow room for the drop itself. Compress the inward part of
    // the fan against the slope instead of stacking it at one depth.
    let height = d + dot(n, delta) - radius;
    let push = 0.5 * (sqrt(height * height + 0.0004) - height);
    return push * n * (1.0 - smoothstep(0.27, 0.36, d));
}

// A leg is bounded by the two actual strikes. Subdivide its volume
// into equal parcels, then use their flight time to distribute births.
// v*t + g*t²/2 is written relative to the chord so even the last
// fractional step of the contact solver meets the receiving surface.
@vertex fn flight_vertex(
    @builtin(vertex_index) ix: u32,
    @location(0) source: vec4f,
    @location(1) initial: vec4f,
    @location(2) flux: vec4f,
    @location(3) support: vec4f,
    @location(4) end: vec4f,
) -> SheetVertex {
    if support.w < 0.0 { return film_vertex(ix, source, initial, flux, support.xyz); }
    let slot = f32(ix / 6u % PARCELS);
    let count = f32(select(PARCELS, PARCELS / 4u, ix >= 6u * PARCELS));
    let cycles = max(1.0, round(FALL_LOOP / max(flux.y, 0.001)));
    let duration = FALL_LOOP / cycles;
    let seed = vec2f(initial.w * 28.1, slot);
    let offset = (slot + noise_hash(seed)) / count;
    let clock = (fall_frame.clock.x - source.w) / duration + offset;
    let phase = fract(clock);
    let cycle = floor(clock) - floor(clock / cycles) * cycles;
    let id = vec2f(seed.x + cycle * 7.3, slot);
    let kick = vec2f(noise_hash(id), noise_hash(id + 16.8));
    let spin = vec2f(noise_hash(id + 53.8), noise_hash(id + 5.7));
    let t = phase * flux.y;
    let chord = end.xyz - source.xyz;
    let first = support.w > 0.0;
    // A stored path may have slid down the surveyed face. Its travel
    // time can be longer than a free fall from the same height. Bound
    // the curvature so that no parcel is launched above the ledge.
    let curve = min(4.905, max(0.0, -chord.y) / max(1e-8, flux.y * flux.y));
    let gravity = vec3f(0.0, select(4.905, curve, first), 0.0);
    let centre = source.xyz + chord * phase + gravity * t * (flux.y - t);
    let velocity = chord / max(0.001, flux.y) + gravity * (flux.y - 2.0 * t);
    var normal = support.xyz;
    let launch = chord / max(0.001, flux.y) + gravity * flux.y;
    var across = normalize(cross(normal, launch) + vec3f(0.00001,0.0,0.0));
    if first {
        // At the brink the support holds the lateral direction.
        across = support.xyz;
        normal = vec3f(-across.z, 0.0, across.x);
        if dot(normal, chord) < 0.0 { normal = -normal; }
    }
    let birth = sheet_age(fall_frame.clock.x - source.w - duration * phase);
    let undulation = sheet_noise(vec2(initial.w, birth), FALL_LOOP, vec2(3.0, 11.7), vec2(11.1)) - 0.5;
    let run = length(centre - source.xyz);
    let spread = min(0.42, 0.35 * run) * (0.17 + 1.43 * kick.y);
    let pulse = sheet_noise(vec2(initial.w, birth), FALL_LOOP, vec2(5.2, 22.4), vec2(7.5)) - 0.5;
    let lateral = 0.94 * flux.z * (kick.x - 0.5) + spread * (spin.x - 0.5) + min(0.21, 0.18 * run) * (undulation + pulse * 0.64);
    let lift = 0.012 + spread * (0.76 * (spin.y - 0.38) + 0.23 * undulation) - min(0.16, run * 0.11) * pulse;
    let radius = pow(max(1e-14, flux.x * duration * (0.2387324 / count)), 1.0 / 3.0);
    let cloud = smoothstep(0.65, 1.0, kick.y);
    // The projected area per unit mass varies inversely with radius.
    // Linearise quadratic drag at the slip speed of the falling clump.
    let air = fall_frame.wind.xyz * 0.36 - 0.5 * (launch + velocity);
    let grain = mix(max(0.002, radius * (1.0 - 0.79 * kick.y)), 0.00052, cloud);
    let drag = 0.000216 * length(air) / grain;
    let drift = air * (t * (drag * t) / (2.0 + drag * t));
    let breakup = smoothstep(0.01, 0.33, run);
    let scatter = (0.56 + 0.56 * kick.y) * mix(0.89, 1.0, breakup);
    var place = centre + scatter * (lateral * across + lift * normal) + drift;
    var separated = 1.0;
    if first {
        let ratio = flux.x / max(1e-8, length(velocity) * flux.z * FALL_TEAR);
        separated = detached_share(ratio, t);
        // Births cluster at the same folds as the sheet. Narrow
        // locally without moving mass along the whole ledge.
        let width = (0.5 + 0.62 * undulation + (0.74 + 0.46 * pulse) * (kick.x - 0.5)) * flux.z;
        let splay = min(0.28, 0.24 * t) * (1.0 + kick.y);
        let fan = (spin.x - 0.5) * across + (spin.y - 0.4) * normal;
        // The rough lip displaces packets together before they fan
        // out in flight. They land back on the swept contact chord.
        let freedom = smoothstep(0.0, 0.14, phase) * (1.0 - smoothstep(0.73, 1.0, phase));
        place = centre + width * across + freedom * (splay * fan + drift
            + normal * (0.18 * undulation + 0.09 * pulse));
    }
    let envelope = array(initial.x, initial.y, initial.z, flux.w, end.w);
    let band = clamp(5.0 * phase - 0.5, 0.0, 4.0);
    let i = u32(band);
    let delta = place - centre;
    let a = rock_push(envelope[i], delta, 0.9 * radius);
    let b = rock_push(envelope[min(4u,i+1u)], delta, 0.9 * radius);
    place += mix(a, b, smoothstep(0.0, 1.0, fract(band)));
    let eye = normalize(view.camera_xyz_time.xyz - place);
    let right = normalize(cross(eye, velocity) + vec3(1e-6, 0.0, 0.0));
    let up = cross(right, eye);
    let vertex = array(0u,1u,2u,2u,1u,3u)[ix%6u];
    let corner = vec2f(f32(vertex & 1u), f32(vertex >> 1u)) * 2.0 - 1.0;
    // Fine spray covers a larger area at lower optical density.
    let group = smoothstep(-0.38, 0.37, undulation + 0.74 * pulse);
    let loose = 0.26 + 0.85 * spin.x * spin.x;
    let size = min(0.047, radius * (loose + (0.14 + 0.77 * group) * (1.0 - kick.y) + cloud * 1.33));
    let extent = max(0.0026, size);
    let shutter = mix(0.0026, 0.009, spin.y);
    let trail = min(0.073, (0.32 * extent + shutter * abs(dot(velocity, up))) * (1.0 - 0.87 * cloud));
    let p = place + extent * right * corner.x + (extent + trail) * up * corner.y;
    let pulse_gain = mix(0.67, 1.45, group) * select(1.0, 1.64, first);
    let alpha = pulse_gain * separated * smoothstep(0.006, 0.098, run) * min(1.0, size / extent) * (1.0 - 0.74 * cloud)
        * (1.0 - smoothstep(0.959, 1.0, phase));
    return SheetVertex(view.view_proj * vec4f(p, 1.0), vec4f(p, phase), vec4f(velocity, initial.w),
        vec4f(kick, alpha, cloud), vec4f(corner.x, -2.0, corner.y, phase),
        0.0, vec3f(0.0), vec2f(0.0), velocity * fall_frame.clock.y, 0.0);
}
