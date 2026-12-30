
fn noise_hash(at: vec2<f32>) -> f32 {
    var p = fract(vec3(at.x, at.y, at.x) * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}
// Read the four corners in bilinear order. Keep the scalar hash
// (including its dot product) identical for values and derivatives.
fn foam_corners(tile: vec2<f32>) -> vec4<f32> {
    let offsets = array(tile, tile + vec2(1.0, 0.0), tile + vec2(0.0, 1.0), tile + 1.0);
    var values: vec4<f32>;
    for (var i = 0u; i < 4u; i++) {
        values[i] = noise_hash(offsets[i]);
    }
    return values;
}

fn foam_noise(p: vec2<f32>) -> f32 {
    let tile = floor(p);
    let f = fract(p);
    let w = f*f*(3.0 - 2.0*f);
    let h = foam_corners(tile);
    return mix(mix(h.x, h.y, w.x), mix(h.z, h.w, w.x), w.y);
}

// The value and both derivatives share four hash evaluations.
fn foam_grain(p:vec2<f32>)->vec3<f32>{
    let i=floor(p);
    let f=fract(p);
    let w=f*f*(3.0-2.0*f);
    let d=6.0*f*(1.0-f);
    let h = foam_corners(i);
    let a=h.x;
    let b=h.y;
    let c=h.z;
    let e=h.w;
    return vec3(mix(mix(a,b,w.x),mix(c,e,w.x),w.y),
        d.x*mix(b-a,e-c,w.y),d.y*mix(c-a,e-b,w.x));
}

// Renew a reading's pattern only at its own wrap, when its weight is
// zero. A steady obstruction then keeps shedding different foam shapes.
fn foam_renewal(cycle: u32, salt: f32) -> vec2<f32> {
    let seed = f32(cycle & 255u);
    return 2.0 * vec2(noise_hash(vec2(seed, salt)),
        noise_hash(vec2(seed, salt + 13.0))) - 1.0;
}

fn gaussian_lower_tail(x: f32) -> f32 {
    return 0.5 * (1.0 + sign(x) * sqrt(1.0 - exp(-0.63662 * x * x)));
}
// Approximate the inverse of gaussian_lower_tail for a one-sided
// interval, clipping only the two infinite tails.
fn film_quantile(cover:f32)->f32 {
    let c=2.*cover-1.;
    return sign(c)*sqrt(-1.57079633*log(max(1.e-7,1.-c*c)));
}
