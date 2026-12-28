// For a submerged waterplane evolve H = eta + P / (density * restoring).
// The source in H is the material derivative of pressure. An endpoint
// contributes to the interval on either side. Its spatial transform is
// independent of depth and current, its time response is not.
fn response(age: f32, projected: vec2<f32>, travel: f32,
            omega: f32, restoring: f32, angle: f32) -> vec4<f32> {
    let half_phase = 0.5 * angle / step.ticks;
    let interval = select(1.0, sin(half_phase)/max(1e-6,half_phase),half_phase>1e-6);
    let centre = age * (angle / step.ticks);
    let u = centre + half_phase;
    let v = centre - half_phase;
    let left = select(vec2(0.0),vec2(cos(u),sin(u)),age < step.ticks);
    let right = select(vec2(0.0),vec2(cos(v),sin(v)),age > 0.0);
    let factor = (left-right) * vec2(1.0/restoring, -1.0/max(omega,1e-6));
    let phi = travel * (age / step.ticks);
    let p = interval * (cos(phi)*projected + sin(phi)*vec2(-projected.y,projected.x));
    return vec4(factor.x*p,factor.y*p);
}

// A centred strike gives half a velocity kick on either side of
// its tick. Propagate both halves by their real ages when a slow
// frame collects several source ticks in one spectral step.
fn aged_half(projected: vec2f, ticks: f32, travel: f32, omega: f32, dispersion: f32) -> vec4f {
    let fraction = ticks / step.ticks;
    let angle = omega * step.seconds * fraction;
    let phase = travel * fraction;
    let p = cos(phase)*projected + sin(phase)*vec2f(-projected.y, projected.x);
    return 0.5 * vec4f((dispersion / max(omega, 1e-6) * sin(angle)) * p, cos(angle)*p);
}

// The time response depends on the age of a strike, local depth
// and local current. It is linear in all impulses at that age.
fn timed_kick(sum: vec2f, age: f32, travel: f32, omega: f32, dispersion: f32) -> vec4f {
    return aged_half(sum, age, travel, omega, dispersion)
        + aged_half(sum, age + 1.0, travel, omega, dispersion);
}

fn project_kick(index: u32, sum: vec2f, age: f32, travel: f32, omega: f32, dispersion: f32) -> vec4f {
    if step.forcing.x == 3u { work.projected[u32(age) * AREA + index] = sum; }
    return timed_kick(sum, age, travel, omega, dispersion);
}

// Both the first moving course and a normal step use the same hull
// transform, finite-depth modes, frequency split and grid cutoff.
fn plane_shape(q: vec2f, local_k: vec2f, spread: f32) -> f32 {
    let a = abs(vec4(q, local_k * (0.5 * spread)));
    let f = select(sin(a) / max(a, vec4(1e-5)), vec4(1.0), a < vec4(1e-5));
    return f.x * f.y * f.z * f.z * f.w * f.w;
}

struct Mode {
    grid_k: vec2f,
    k: vec2f,
    magnitude: f32,
    share: f32,
    nyquist: f32,
    dispersion: f32,
    restoring: f32,
    omega: f32,
}
fn mode_at(index: u32) -> Mode {
    let bin = vec2<i32>(i32(index % WAKE_SIDE), i32(index / WAKE_SIDE));
    let signed = select(bin, bin - vec2(i32(WAKE_SIDE)), bin >= vec2(i32(WAKE_SIDE / 2u)));
    let grid_k = vec2<f32>(signed) * (TAU / f32(WAKE_SIDE));
    let k = grid_k / step.metres;
    let magnitude = length(k);
    let divider = TAU / WAKE_DIVIDER_METRES;
    let short = smoothstep(0.8 * divider, 1.2 * divider, magnitude);
