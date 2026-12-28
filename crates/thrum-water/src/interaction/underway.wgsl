// Integral of exp((loss + i frequency) t) (1 - t/T) on [0,T].
// Use the same loss per tick as an open-water crossing. The series
// covers short runs and the limit as a boat travels with a crest.
fn tapered(frequency: f32, duration: f32) -> vec2f {
    let x = duration * (log(OPEN_WATER_RETENTION) / step.seconds);
    let y = frequency * duration;
    let norm = x * x + y * y;
    let z = vec2f(x, y);
    let square = vec2f(x * x - y * y, 2. * x * y);
    if norm < 0.015625 {
        return duration * (vec2f(0.5, 0.) + z / 6. + square / 24.);
    }
    let top = exp(x) * vec2f(cos(y), sin(y)) - vec2f(1.,0.) - z;
    let product = vec2f(dot(top, square), dot(top, vec2f(-square.y, square.x)));
    return (duration / (norm * norm)) * product;
}

// Keep recent forcing at full strength and ease in the older quarter
// without the pressure step of suddenly inserting a loaded vessel.
fn course_integral(frequency: f32, duration: f32) -> vec2f {
    return 4. * tapered(frequency, duration) - 3. * tapered(frequency, 0.75 * duration);
}

@compute @workgroup_size(64)
fn underway(@builtin(global_invocation_id) invocation: vec3u) {
    let index = invocation.x;
    let mode = mode_at(index);
    var state = vec4f(0.);
    if mode.share > 0. && mode.omega > 0. && mode.nyquist > 0. {
        for (var i = 0u; i < step.source_count; i++) {
            // At start only, axis length stores the admitted time, and
            // the two ordinary pressure-age fields carry world velocity.
            let p = patches[step.source_first + i];
            let duration = length(p.axis);
            let axis = p.axis / duration;
            let v = vec2f(p.age, bitcast<f32>(p.detail)) - step.current;
            let nu = dot(mode.k, v);
            let local_k = vec2f(dot(mode.k, axis), dot(mode.k, vec2f(-axis.y, axis.x)));
            let shape = plane_shape(local_k * p.footprint, local_k, p.spread);
            let phase = -dot(mode.grid_k, p.place);
            let plus = course_integral(nu + mode.omega, duration);
            let minus = course_integral(nu - mode.omega, duration);
            // H = eta + P/(rho r). The material derivative of pressure
            // drives H with -i nu P/(rho r). Integrate its cosine and
            // sine responses for the displacement and potential together.
            let sum = plus + minus;
            let h = vec2f(sum.y, -sum.x) / mode.restoring;
            let potential = (plus - minus) / mode.omega;
            let amplitude = 0.5 * nu * p.impulse * shape;
            state += amplitude * rotate(vec4f(h, potential), vec2f(cos(phase), sin(phase)));
        }
        state *= mode.share * mode.nyquist / (WATER_DENSITY * step.metres * step.metres);
    }
    work.fft[index] = state;
}
