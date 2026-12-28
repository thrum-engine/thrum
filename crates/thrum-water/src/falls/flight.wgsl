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

// A changing boundary carries the interval of live ages along the
// arc. Intersect both the sheet and its drops with the same interval.
fn release_span(code: f32, duration: f32) -> vec2f {
    let slots = vec2f(vec2u(u32(code) & 4095u, u32(code) >> 12u));
    return slots * ((duration + 2.0 * FALL_BLEND) / 4095.0) - FALL_BLEND;
}

fn release_share(code: f32, duration: f32, age: f32) -> f32 {
    if code < 4096.0 { return 1.0; }
    let times = release_span(code,duration);
    let coverage = smoothstep(vec2f(age - FALL_BLEND),vec2f(age + FALL_BLEND),times);
    return coverage.y - coverage.x;
}

// A partial interval uses the slot that holds air_growth on a steady arc.
fn release_growth(code: f32, flux: f32, speed: f32) -> f32 {
    if code < 4096.0 { return code; }
    return 2.0 * 1.24 * 0.0197 * pow(max(0.0,flux),0.43) * speed;
}

// A leg is bounded by the two actual strikes. Subdivide its volume
// into equal parcels, then use their flight time to distribute births.
// v*t + g*t²/2 is written relative to the chord so even the last
// fractional step of the contact solver meets the receiving surface.
@vertex fn flight_vertex(
    @builtin(vertex_index) ix: u32,
    @location(0) source: vec4f,
    @location(1) initial: vec4f,
    @location(2) flow: vec4f,
    @location(3) support: vec4f,
    @location(4) end: vec4f,
) -> SheetVertex {
    if support.w < 0.0 {
        if support.w < -1.5 { return pool_vertex(ix,source,initial,flow,support.xyz,end.xy); }
        if ix >= 6u { return rock_spray(ix - 6u,source,initial,flow,support.xyz,end.xy); }
        var wet = film_vertex(ix,source,initial,flow,support.xyz);
        wet.on_rock = 1.0 + end.w;
        return wet;
    }
    let flux = vec4f(flow.xy, abs(flow.z), flow.w);
    if ix >= 6u * PARCELS { return fan_vertex(ix - 6u * PARCELS, source, initial, flux, support, end, flow.z < 0.0); }
    var slot = f32(ix / 6u);
    // Emit on the same timeline on both sides of the short-hop
    // threshold. The travel time clips the living parcels. It must
    // not retime every past release when the water level changes.
    let period = exp2(ceil(log2(max(1.0, flux.y))));
    let interval = period / f32(PARCELS);
    if support.w >= 4096.0 {
        // Skip slots strictly younger than the first possible birth.
        // Keep the original label, volume transfer and stochastic phase.
        let first = release_span(support.w,flux.y).x - FALL_BLEND;
        slot += floor(max(0.0,first) / interval);
        if slot >= f32(PARCELS) {
            var gone: SheetVertex;
            gone.clip = vec4f(0.0, 0.0, -1.0, 1.0);
            return gone;
        }
    }
    let clock = (fall_frame.clock.x - source.w) / interval;
    let label = floor(clock) - slot;
    // Longer falls share the same even launches. Transfer the volume
    // of alternate releases before doubling the spacing.
    let odd = fract(0.5 * label) * 2.0;
    let transfer = smoothstep(0.82, 1.0, flux.y / period);
    let volume = flux.x * interval * (1.0 + transfer * (1.0 - 2.0 * odd));
    let released = period * (label - floor(label * (interval / FALL_LOOP)) * (FALL_LOOP / interval));
    let row = floor(released / f32(PARCELS));
    let id = vec2f(initial.w * 28.1 + row * 7.3, released - row * f32(PARCELS));
    let t = (fract(clock) + slot) * interval - noise_hash(id + 12.59) / f32(PARCELS);
    let presence = release_share(support.w,flux.y,t);
    if t <= 0.0 || t >= flux.y || presence < 0.003 {
        var gone: SheetVertex;
        gone.clip = vec4f(0.0, 0.0, -1.0, 1.0);
        return gone;
    }
    let phase = t / flux.y;
    let kick = vec2f(noise_hash(id), noise_hash(id + 16.8));
    let spin = vec2f(noise_hash(id + 53.8), noise_hash(id + 5.7));
    let chord = end.xyz - source.xyz;
    let first = source.w == 0.0;
    // A stored path may have slid down the surveyed face. Its travel
    // time can be longer than a free fall from the same height. Bound
    // the curvature so that no parcel is launched above the ledge.
    let curve = min(4.905, max(0.0, -chord.y) / max(1e-8, flux.y * flux.y));
    let gravity = vec3f(0.0, select(4.905, curve, first), 0.0);
    let centre = source.xyz + chord * phase + gravity * t * (flux.y - t);
    let velocity = chord / max(0.001, flux.y) + gravity * (flux.y - 2.0 * t);
    var normal = normalize(support.xyz);
    let launch = chord / max(0.001, flux.y) + gravity * flux.y;
    var across = normalize(cross(normal, launch) + vec3f(0.00001,0.0,0.0));
    if first {
        // At the brink the support holds the lateral direction.
        across = support.xyz;
        normal = vec3f(-across.z, 0.0, across.x);
        if dot(normal, chord) < 0.0 { normal = -normal; }
    }
    let birth = sheet_age(fall_frame.clock.x - source.w - t);
    let undulation = sheet_noise(vec2(initial.w, birth), FALL_LOOP, vec2(3.0, 11.7), vec2(11.1)) - 0.5;
    let run = length(centre - source.xyz);
    let spread = min(0.42, 0.35 * run) * (0.17 + 1.43 * kick.y);
    let pulse = sheet_noise(vec2(initial.w, birth), FALL_LOOP, vec2(5.2, 22.4), vec2(7.5)) - 0.5;
    let lateral = 0.94 * flux.z * (kick.x - 0.5) + spread * (spin.x - 0.5) + min(0.21, 0.18 * run) * (undulation + pulse * 0.64);
    let lift = 0.012 + spread * (0.76 * (spin.y - 0.38) + 0.23 * undulation) - min(0.16, run * 0.11) * pulse;
    let radius = pow(max(1e-14, volume * 0.2387324), 1.0 / 3.0);
    let cloud = smoothstep(0.65, 1.0, kick.y);
    // The projected area per unit mass varies inversely with radius.
    // Linearise quadratic drag at the slip speed of the falling clump.
    let air = fall_frame.wind.xyz * 0.36 - 0.5 * (launch + velocity);
    let grain = mix(max(0.002, radius * (1.0 - 0.79 * kick.y)), 0.00052, cloud);
    let drag = 0.000216 * length(air) / grain;
    let drift = air * (t * (drag * t) / (2.0 + drag * t));
    let breakup = smoothstep(0.01, 0.33, run);
    let scatter = (0.43 + 0.56 * kick.y) * mix(0.69, 1.0, breakup);
    var place = centre + scatter * (lateral * across + lift * normal) + drift;
    let core = clear_fraction(t, flux.x / flux.z, length(velocity), release_growth(support.w,flux.x/flux.z,length(launch)));
    var separated = 1.0 - 0.69 * smoothstep(0.03,0.93,core);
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
    place = centre + constrain_fan(initial.xyz, flux.w, end.w, phase, place - centre, 0.9 * radius);
    let eye = normalize(view.camera_xyz_time.xyz - place);
    let direction = velocity + (place - centre) / max(0.16, t);
    let right = normalize(cross(eye, direction) + vec3(1e-6, 0.0, 0.0));
    let up = cross(right, eye);
    let vertex = array(0u,1u,2u,2u,1u,3u)[ix%6u];
    let corner = vec2f(f32(vertex & 1u), f32(vertex >> 1u)) * 2.0 - 1.0;
    // Each parcel contains many smaller drops. Integrate their area
    // over a spreading footprint and a short exposure along the flight.
    let group = smoothstep(-0.38, 0.37, undulation + 0.74 * pulse);
    let fan = mix(0.003,0.12,kick.y) * min(0.36,t);
    let width = min(0.064, 1.36 * radius + fan) * mix(0.29,1.27,spin.x);
    let shutter = mix(0.0015,0.013,spin.y * spin.y);
    let travel = shutter * abs(dot(direction, up));
    let lengthwise = width + min(0.058,travel) * (1.0 - 0.81 * cloud);
    let p = place + width * right * corner.x + lengthwise * up * corner.y;
    let grain_area = 0.75 * volume / max(0.0015, 0.52 * grain);
    let optical_depth = grain_area / max(0.00001, 1.47 * width * lengthwise);
    let pulse_gain = mix(0.56, 1.43, group) * select(1.1, 1.63, first);
    let alpha = presence * pulse_gain * separated * smoothstep(0.006, 0.098, run)
        * (1.0 - exp(-optical_depth)) * (1.0 - 0.74 * cloud)
        * (1.0 - smoothstep(0.959, 1.0, phase));
    return SheetVertex(view.view_proj * vec4f(p, 1.0), vec4f(p, phase), vec4f(velocity, initial.w),
        vec4f(kick, alpha, cloud), vec4f(corner.x, -2.0, corner.y, phase),
        vec3f(0.0), vec3f(0.0), vec2f(width,lengthwise), direction * fall_frame.clock.y, 0.0);
}
