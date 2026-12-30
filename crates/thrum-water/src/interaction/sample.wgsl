struct WakeSettings {
    origins: array<vec4<f32>, 4>,
    clocks: vec4<f32>,
    bases: vec4<u32>,
    fine_origins: array<vec4<f32>, 2>,
    fine_clock: vec4<f32>,
    fine_bases: vec4<u32>,
}

// Channel zero is height. Channel one is the surface velocity
// potential in m²/s. Keep the same spatial stencil and clock for
// both. Callers pass a constant so a height-only path stays scalar.
fn wake_cell(point: vec2<u32>, base: u32, channel: u32) -> f32 {
    return wake_endpoints[base + point.y * WAKE_SIDE + point.x][channel];
}

fn wake_neighbour(point: vec2<i32>, base: u32, channel: u32) -> f32 {
    return wake_cell(vec2<u32>(clamp(point, vec2(0), vec2(i32(WAKE_SIDE) - 1))), base, channel);
}

// Value and its spatial derivative, using the same interpolation for
// displacement, shading and game queries. The window does not repeat.
fn wake_plane(world: vec2<f32>, window: vec4<f32>, base: u32, channel: u32) -> vec4<f32> {
    let grid = (world - window.xy) / window.z;
    if any(grid < vec2(0.0)) || any(grid >= vec2(f32(WAKE_SIDE - 1u))) {
        return vec4(0.0);
    }
    let at = vec2<u32>(floor(grid));
    let w = fract(grid);
    var centre: array<f32, 4>;
    for (var i = 0u; i < 4u; i++) {
        centre[i] = wake_cell(at + vec2(i & 1u, i >> 1u), base, channel);
    }
    let a = centre[0];
    let b = centre[1];
    let c = centre[2];
    let d = centre[3];
    let value = mix(mix(a, b, w.x), mix(c, d, w.x), w.y);
    if all(vec4(a,b,c,d) == vec4(0.0)) { return vec4(value, 0.0, 0.0, 0.0); }
    // Interpolate the centred derivatives, so normals agree on both sides
    // of a sample-cell edge even at the narrow reflection of the Sun.
    let p = vec2<i32>(at);
    let offsets = array(
        vec2(-1, 0), vec2(0, -1), vec2(2, 0), vec2(1, -1),
        vec2(-1, 1), vec2(0, 2), vec2(2, 1), vec2(1, 2),
    );
    var outside: array<f32, 8>;
    for (var i = 0u; i < 8u; i++) {
        outside[i] = wake_neighbour(p + offsets[i], base, channel);
    }
    let outside_a = vec2(outside[0], outside[1]);
    let outside_b = vec2(outside[2], outside[3]);
    let outside_c = vec2(outside[4], outside[5]);
    let outside_d = vec2(outside[6], outside[7]);
    let slope_a = vec2(b, c) - outside_a;
    let slope_b = (vec2(a, d) - outside_b) * vec2(-1., 1.);
    let slope_c = (vec2(d, a) - outside_c) * vec2(1., -1.);
    let slope_d = outside_d - vec2(c, b);
    let slope = mix(mix(slope_a, slope_b, w.x), mix(slope_c, slope_d, w.x), w.y);
    // The same neighbours give the Laplacian at the four nodes.
    // Differentiating a bilinearly interpolated slope in screen space
    // instead gives a jump in lighting at every cell boundary.
    let lap_a = (b-a) + (c-a) + (outside_a.x-a) + (outside_a.y-a);
    let lap_b = (a-b) + (d-b) + (outside_b.x-b) + (outside_b.y-b);
    let lap_c = (d-c) + (a-c) + (outside_c.x-c) + (outside_c.y-c);
    let lap_d = (c-d) + (b-d) + (outside_d.x-d) + (outside_d.y-d);
    let lap = mix(mix(lap_a, lap_b, w.x), mix(lap_c, lap_d, w.x), w.y);
    return vec4(value, slope / (2.0 * window.z), lap / (window.z * window.z));
}

fn wake_blend(previous: vec4<f32>, current: vec4<f32>, clock: vec4<f32>, offset: f32,
              lap: ptr<function, f32>) -> vec4<f32> {
    let interval = max(1e-6, clock.y);
    let weight = clamp(clock.x + offset / interval, 0.0, 1.0);
    let state = mix(previous, current, weight);
    *lap += state.w;
    return vec4(state.xyz, (current.x - previous.x) / interval);
}

fn wake_channel(world: vec2<f32>, seconds_from_display: f32, channel: u32, lap: ptr<function, f32>) -> vec4<f32> {
    if wake_settings.clocks.z == 0.0 {
        return vec4(0.0);
    }
    let previous = wake_plane(world, wake_settings.origins[0], wake_settings.bases.x, channel)
        + wake_plane(world, wake_settings.origins[1], wake_settings.bases.y, channel);
    let current = wake_plane(world, wake_settings.origins[2], wake_settings.bases.z, channel)
        + wake_plane(world, wake_settings.origins[3], wake_settings.bases.w, channel);
    var wake = wake_blend(previous, current, wake_settings.clocks, seconds_from_display, lap);
    if wake_settings.fine_clock.z != 0.0 {
        let fine_previous = wake_plane(world, wake_settings.fine_origins[0], wake_settings.fine_bases.x, channel);
        let fine_current = wake_plane(world, wake_settings.fine_origins[1], wake_settings.fine_bases.y, channel);
        wake += wake_blend(fine_previous, fine_current, wake_settings.fine_clock, seconds_from_display, lap);
    }
    return wake;
}

fn wake_surface(world: vec2<f32>, lap: ptr<function, f32>) -> vec4<f32> {
    return wake_channel(world, 0., 0u, lap);
}

fn wake_at(world: vec2<f32>, seconds_from_display: f32) -> vec4<f32> {
    var unused = 0.;
    return wake_channel(world, seconds_from_display, 0u, &unused);
}

// In the linear solver the horizontal orbital velocity is grad(phi).
// It vanishes when the pressure has settled to a stationary dent.
fn wake_velocity(world: vec2<f32>, seconds_from_display: f32) -> vec2<f32> {
    var unused = 0.;
    return wake_channel(world, seconds_from_display, 1u, &unused).yz;
}
