// The crown lift is drawn only, so it is kept off the floating hulls the
// query answers for. It falls with distance from each hull over a band
// twice the lift's ceiling, so the drawn sheet ramps down gently instead
// of standing as a wall the mesh cannot resolve. Returns the weight and
// its gradient in world metres.
fn crest_contact(place: vec2<f32>, shape: CrestField) -> vec3<f32> {
    let band = max(6.0, 2.0 * shape.crown.y);
    if shape.hulls[0].z <= 0. || any(abs(place - shape.anchor_gain.xy) > shape.group.yz + vec2(band)) {
        return vec3(0.);
    }
    var contact = vec3(0.0);
    for (var i = 0u; i < 16u; i++) {
        let hull = shape.hulls[i];
        if hull.z <= 0.0 { break; }
        let offset = place - hull.xy;
        let d2 = dot(offset, offset);
        let reach = hull.z + band;
        if d2 >= reach * reach { continue; }
        let distance = sqrt(d2);
        let x = clamp((distance - hull.z) / band, 0.0, 1.0);
        let weight = 1.0 - x * x * (3.0 - 2.0 * x);
        if weight > contact.x {
            let rate = -6.0 * x * (1.0 - x) / band;
            contact = vec3(weight, rate * offset / max(distance, 1e-6));
        }
    }
    return contact;
}

fn crest_weight(rest: vec2<f32>, depth: f32, gain: f32, shape: CrestField) -> f32 {
    let dr = abs(rest - shape.anchor_gain.xy);
    return clamp(gain, 0.0, 1.0) * smoothstep(8.0, 32.0, depth) *
        (1.0 - smoothstep(120.0, 240.0, max(dr.x, dr.y)));
}

// Compress the forward shoulder of each moving ridge. The same phase
// feeds the drawn map and the determinant used for whitewater birth.
const CREST_FORWARD_PHASE: f32 = -0.26;

// The wind band compresses the forward shoulder of a passing wave.
// Store displacement and its horizontal differential from the same
// phase. An unused result can be eliminated in foam or history passes.
struct Ridge {
    shift: vec2<f32>,
    derivative: vec3<f32>,
}
fn ridge_at(world: vec2<f32>, shape: CrestField, support: f32) -> Ridge {
    var ridge = Ridge(vec2(0.), vec3(1., 0., 1.));
    if support <= 0. {return ridge;}
    let xz = world - shape.anchor_gain.xy;
    for (var i = 0u; i < 8u; i++) {
        let mode = shape.modes[i];
        if mode.w == 0. {continue;}
        let theta = dot(mode.xy, xz) + mode.z + CREST_FORWARD_PHASE;
        let scale = -shape.anchor_gain.z * support * mode.w;
        ridge.shift += scale * sin(theta) * mode.xy;
        ridge.derivative += scale * cos(theta) * vec3(mode.x * mode.x, mode.x * mode.y, mode.y * mode.y);
    }
    return ridge;
}

fn crest_map_jacobian(world: vec2<f32>, shape: CrestField, support: f32) -> f32 {
    let d = ridge_at(world, shape, support).derivative;
    return d.x * d.z - d.y * d.y;
}

// Estimate a bound crest on the scale of the wind band. The leading
// term is k h²/2. Limit the rise to twice the RMS wave height,
// preserving a continuous derivative. Spray uses the same law.
fn swell_rise(height: f32, shape: CrestField) -> vec2<f32> {
    let h = max(0., height);
    let slope = shape.group.x * h;
    let rise = 0.5 * slope * h;
    let weight = shape.crown.y / (shape.crown.y + rise);
    return shape.anchor_gain.w * weight * vec2(rise, slope * weight);
}
