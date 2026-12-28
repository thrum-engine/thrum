    let fine = level == 2u;
    let band = select(short, 1.0 - short, level == 1u);
    let divider_fine = TAU / FINE_DIVIDER_METRES;
    let short_fine = smoothstep(0.8 * divider_fine, 1.2 * divider_fine, magnitude);
    let share = select(
        band,
        select(band - short_fine, short_fine, fine),
        (step.level & FINE_SPLIT) != 0u && level != 1u
    );
    // Taper the Nyquist bins; fractional translations of unpaired bins
    // otherwise make a real pressure or a real state complex.
    let nyquist = 1.0 - smoothstep(2.7, 3.14159265, max(abs(grid_k.x), abs(grid_k.y)));
    // tanh has rounded to 1 above this argument. Keep it away from
    // implementations that evaluate the hyperbolic ratio using exp(2x).
    let dispersion = magnitude * select(tanh(min(magnitude * step.depth, 9.0)), 1.0, step.depth == 0.0);
    let restoring = WATER_GRAVITY + select(0.0, CAPILLARY_COEFFICIENT * magnitude * magnitude, fine);
    let omega = sqrt(restoring * dispersion);
    return Mode(grid_k, k, magnitude, share, nyquist, dispersion, restoring, omega);
}

@compute @workgroup_size(64)
fn advance(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let index = invocation.x;
    let mode = mode_at(index);
    let grid_k = mode.grid_k;
    let k = mode.k;
    let magnitude = mode.magnitude;
    let share = mode.share;
    let nyquist = mode.nyquist;
    let dispersion = mode.dispersion;
    let restoring = mode.restoring;
    let omega = mode.omega;
    let angle = step.seconds * omega;
    let cosine = cos(angle);
    var sinc = step.seconds;
    if omega > 0.0 {
        sinc = sin(angle) / omega;
    }
    let travel = -dot(k, step.current) * step.seconds;
    var radiation=vec4(0.0);
    var impulse=vec2(0.0);
    var offsets = vec4f(0.);
    let displaced = (step.forcing.y & 0x80000000u) != 0u;
    if share > 0.0 && magnitude > 0.0 && step.source_count > 0u {
        if step.forcing.x == 4u {
            var remaining = step.forcing.y;
            while remaining != 0u {
                let age = firstLeadingBit(remaining);
                remaining &= ~(1u << age);
                let sum = work.projected[age * AREA + index];
                radiation += timed_kick(sum, f32(age), travel, omega, dispersion);
            }
        } else if step.forcing.x == 2u {
            // The producer and these consumers have the same frequency
            // split. No reader can visit a bin skipped by the producer.
            impulse=work.projected[index];
            if displaced {
                let base = (u32(step.ticks) + 2u) * AREA + index;
                offsets = vec4f(work.projected[base], work.projected[base + AREA]);
            }
            var remaining=step.forcing.y & 0x7fffffffu;
            while remaining != 0u {
                let age=firstLeadingBit(remaining);
                remaining &= ~(1u << age);
                let plane=work.projected[(age+1u)*AREA+index];
                radiation += response(f32(age),plane,travel,omega,restoring,angle);
            }
        } else {
            // Patches arrive in tick order. Keep only the current age's
            // pressure in registers, even after an eight-tick hitch.
            var last=-1.0;
            var plane=vec2(0.0);
            var age = -1.0;
            for (var i = 0u; i < step.source_count; i++) {
                let source = patches[step.source_first + i];
                let across = vec2(-source.axis.y, source.axis.x);
                let local_k = vec2(dot(k, source.axis), dot(k, across));
                let q = local_k * source.footprint;
                let phase = -dot(grid_k, source.place);
                let rotation = vec2(cos(phase), sin(phase));
                if source.spread > 0.0 {
                    if last != source.age {
                        if last>=0.0 {
                            if step.forcing.x==1u { work.projected[(u32(last)+1u)*AREA+index]=plane; }
                            radiation += response(last,plane,travel,omega,restoring,angle);
                        }
                        plane=vec2(0.0);
                        last=source.age;
                    }
                    // Unit area rectangle convolved with a tent.
                    let shape = plane_shape(q, local_k, source.spread);
                    plane += (source.impulse*shape)*rotation;
                    if source.detail != 0u {
                        let change = (bitcast<f32>(source.detail) * shape) * rotation;
                        if source.age == step.ticks { offsets += vec4f(change, 0., 0.); }
                        if source.age == 0.0 { offsets += vec4f(0., 0., change); }
                    }
                } else {
                    if source.spread < -1.5 {
                        // A swept volume adds height, with no change of
                        // potential at its instant. Advance both by its age.
                        let t=source.age/step.ticks;
                        let yaw=phase+travel*t;
                        let h=(source.impulse*exp(-0.5*dot(q,q)))*vec2(cos(yaw),sin(yaw));
                        radiation+=vec4(cos(angle*t)*h,(-restoring*sin(angle*t)/max(omega,1e-6))*h);
                        continue;
                    }
                    let strength = -source.impulse * exp(-0.5 * dot(q, q));
                    var projected = strength * rotation;
                    if source.detail != 0u {
                        // One Gaussian at +sigma minus the one at -sigma.
                        // Their phase difference is -2i sin(k_parallel sigma).
                        projected = (2.0 * strength * sin(q.x)) * vec2(rotation.y, -rotation.x);
                    }
                    if source.spread < 0.0 {
                        // At the instant of contact only potential jumps.
                        // Height accumulates over the time since contact.
                        radiation += 2. * aged_half(projected, source.age, travel, omega, dispersion);
                        continue;
                    }
                    if step.ticks > 1.0 && source.age != age {
                        if age >= 0.0 {
                            radiation += project_kick(index, impulse, age, travel, omega, dispersion);
                        }
                        age = source.age;
                        impulse = vec2f(0.0);
                    }
                    impulse += projected;
                }
            }
            if last >= 0.0 {
                if step.forcing.x==1u { work.projected[(u32(last)+1u)*AREA+index]=plane; }
                radiation += response(last,plane,travel,omega,restoring,angle);
            }
            if age >= 0.0 {
                radiation += project_kick(index, impulse, age, travel, omega, dispersion);
                impulse = vec2f(0.0);
            } else if step.forcing.x == 1u {
                work.projected[index] = impulse;
            }
        }
        // Store eta + P_ref/(rho*g), but integrate the actual P. Convert
        // the start to eta + P/(rho*g) and propagate that offset through
        // the span. Undo only the final offset. Interior conversions cancel.
        if displaced {
            if step.forcing.x == 1u {
                let base = (u32(step.ticks) + 2u) * AREA + index;
                work.projected[base] = offsets.xy;
                work.projected[base + AREA] = offsets.zw;
            }
            let old = cos(travel)*offsets.xy + sin(travel)*vec2f(-offsets.y, offsets.x);
            radiation += vec4f((cosine*old-offsets.zw)/restoring, -sinc*old);
        }
        radiation *= share * nyquist / (WATER_DENSITY * step.metres * step.metres);
        impulse *= 0.5 * share * nyquist / (WATER_DENSITY * step.metres * step.metres);
    }
    let start = work.fft[AREA + index];
    let h = start.xy;
    let p = start.zw + impulse;
    let state = vec4(cosine * h + dispersion * sinc * p, cosine * p - restoring * sinc * h);
    work.fft[index] = rotate(state, vec2(cos(travel), sin(travel))) + vec4(0.0, 0.0, impulse) + radiation;
}

@compute @workgroup_size(64)
fn blend_depth(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let index = invocation.x;
    let cell = cells[step.cell_base + index];
    if cell.region != step.region {
        return;
    }
    let at = vec2(index % WAKE_SIDE, index / WAKE_SIDE);
    let edge = min(at, vec2(WAKE_SIDE - 1u) - at);
    let distance = f32(min(edge.x, edge.y)) / f32(WAKE_SIDE);
    var border = smoothstep(0., 0.125, distance);
    let direction = bitcast<vec2<f32>>(step.forcing.zw);
    if any(direction != vec2(0.)) {
        // A boat-following window sweeps over its own trail. Let
        // outgoing crests decay over the outer quarter of the grid
        // at the retreating sides. Fixed boundaries retain their
        // original loss, including the opposite shore of a channel.
        let margin = vec2<f32>(edge) / f32(WAKE_SIDE);
        let interior = min(vec2(1.), 4. * margin);
        let rim = vec2(1.) - interior;
        let gradual = interior / (interior + 0.075 * rim * rim);
        let side = sign(vec2<f32>(at) - vec2(f32(WAKE_SIDE) * 0.5));
        let outflow = clamp(-side * direction, vec2(0.), vec2(1.));
        let fixed = smoothstep(vec2(0.), vec2(0.125), margin);
        let loss = mix(fixed, gradual, outflow);
        border = min(loss.x, loss.y);
    }
    let shore = select(1.0, cell.blend * cell.blend, cell.low == REST_DEPTH);
    let decay = pow(border * shore * OPEN_WATER_RETENTION, step.ticks) * exp(-cell.shore_loss * step.seconds);
    var weight = 0.0;
    if cell.low == step.depth_index {
        weight += 1.0 - cell.blend;
    }
    if cell.high == step.depth_index {
        weight += cell.blend;
    }
