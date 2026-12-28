// Between two strikes a layer of drops grows into the stream from
// both free surfaces. Compare its width to the remaining water depth.
fn clear_fraction(age: f32, flux: f32, speed: f32, growth: f32) -> f32 {
    let spread = 0.78 * age * growth * speed / max(flux, 1e-8);
    return 1.0 / (1.0 + spread * spread);
}

fn constrain_fan(planes: vec3f, fourth: f32, fifth: f32, phase: f32, delta: vec3f, radius: f32) -> vec3f {
    let envelope = array(planes.x, planes.y, planes.z, fourth, fifth);
    let band = clamp(5.0 * phase - 0.5, 0.0, 4.0);
    let i = u32(band);
    let a = rock_push(envelope[i], delta, radius);
    let b = rock_push(envelope[min(4u,i+1u)], delta, radius);
    return delta + mix(a, b, smoothstep(0.0, 1.0, fract(band)));
}

// Both the incoming arc and returning spray meet the same moving
// surface. Use the falling root and limit the extrapolation on a
// short flight whose launch may itself be submerged by this wave.
fn landing_delay(height: f32, incoming: f32, duration: f32) -> f32 {
    let hit_speed = sqrt(max(0.0,incoming*incoming - 19.62 * height));
    return clamp(-2.0 * height / max(0.01,incoming + hit_speed),-0.25 * duration,0.25 * duration);
}

// Begin at the same swept hit as the wet film, with the tangential
// velocity left after impact. Retraction rounds off the free edges.
fn fan_vertex(ix: u32, source: vec4f, initial: vec4f, flux: vec4f, support: vec4f, end: vec4f, pool: bool) -> SheetVertex {
    if source.w == 0.0 {
        var gone: SheetVertex;
        gone.clip = vec4f(0.0, 0.0, -1.0, 1.0);
        return gone;
    }
    let grid = ix / 6u;
    if support.w >= 4096.0 {
        let times = release_span(support.w,flux.y);
        let row = f32(grid / 4u);
        let dt = flux.y / f32(FAN_ROWS);
        if (row + 1.0) * dt <= times.x - FALL_BLEND || row * dt >= times.y + FALL_BLEND {
            var gone: SheetVertex;
            gone.clip = vec4f(0.0,0.0,-1.0,1.0);
            return gone;
        }
    }
    let corner = array(0u,1u,2u,2u,1u,3u)[ix%6u];
    let x = 0.5 * f32((grid % 4u) + (corner & 1u)) - 1.0;
    let phase = f32((grid / 4u) + (corner >> 1u)) / f32(FAN_ROWS);
    let duration = max(0.0001, flux.y);
    var age = phase * duration;
    let chord = end.xyz - source.xyz;
    let half_g = vec3f(0.0, 4.905, 0.0);
    let launch = chord / duration + half_g * duration;
    // Continue the same arc to the wave at the foot. The positive
    // root of the falling branch avoids an early cut above a trough.
    var time_left = duration - age;
    if pool && phase > 0.5 {
        let level = clamp(wake_at(end.xz,0.0).x,-0.42,0.42);
        let speed_in = max(0.0,4.905 * duration - chord.y / duration);
        let delay = landing_delay(level,speed_in,duration);
        age += smoothstep(0.5,1.0,phase) * delay;
        time_left = max(0.0,duration + delay - age);
    }
    let velocity = chord / duration + half_g * (duration - 2.0 * age);
    let speed = max(0.05, length(velocity));
    let centre = source.xyz + chord * (age / duration) + half_g * age * (duration - age);
    let along = normalize(velocity + vec3f(0.0,-0.00001,0.0));
    let axis = cross(support.xyz, launch);
    let across = normalize(axis - along * dot(along,axis) + vec3f(1e-6,0.0,0.0));
    let face = cross(along, across);
    let area = flux.x / speed;
    let radius = sqrt(area / 3.14159265);
    let depth = area / max(0.001, flux.z);
    let retreat = age * sqrt(2.0 * FALL_CAPILLARY / max(0.00001, depth));
    let splay = max(0.0, length(support.xyz) - 1.0);
    let spreading = min(0.20, (0.17 * splay + 0.08) * age);
    let half_width = max(radius, 0.5 * flux.z + spreading - retreat);
    let thickness = area / max(0.0001, 2.0 * half_width);
    let fraction = clear_fraction(age, flux.x / flux.z, speed, release_growth(support.w,flux.x/flux.z,length(launch)));
    let u = initial.w + x * 0.5 * flux.z;
    let birth = sheet_age(fall_frame.clock.x - source.w - age);
    let advance = vec2f(u, birth);
    let roll = sheet_noise(advance, FALL_LOOP, vec2f(4.1, 10.1), vec2f(11.9,37.7)) - 0.5;
    let fold = sheet_noise(advance, FALL_LOOP, vec2f(9.2, 19.7), vec2f(7.5)) - 0.5;
    let freedom = smoothstep(0.0,0.14,phase) * (1.0 - smoothstep(0.81,1.0,phase));
    let shift = min(0.21, age * (0.57 + 0.21 * splay)) * (0.5 + 0.5 * freedom);
    let lateral = half_width * x * (1.0 + 0.59 * roll) + shift * (roll + 0.53 * fold);
    let stagger = 1.0 - abs(2.0 * phase - 1.0);
    let lift = 0.55 * thickness * (1.0 - x * x) + shift * (0.82 * fold - 0.94 * roll);
    let delta = across * lateral + face * lift + along * (0.32 * half_width * fold * stagger);
    let place = centre + constrain_fan(initial.xyz, flux.w, end.w, phase, delta, min(radius, 0.5 * thickness));
    return SheetVertex(view.view_proj * vec4f(place, 1.0), vec4f(place, source.w + age),
        vec4f(velocity,u), vec4f(half_width, thickness, fraction, radius),
        vec4f(x,-4.0,0.0,phase),vec3f(0.0),face,vec2f(time_left, age),velocity*fall_frame.clock.y,release_share(support.w,duration,phase*duration));
}

fn fan_shade(input: SheetVertex, footprint: vec2f, folded: vec3f) -> FallOutput {
    if input.on_rock < 0.003 { discard; }
    let point = input.world_time.xyz;
    let x = input.across_fraction.x;
    let thickness = input.discharge.y;
    let fraction = input.discharge.z;
    let birth = sheet_age(fall_frame.clock.x - input.world_time.w);
    let source = vec2f(input.velocity_along.w, birth);
    let roll = sheet_noise(source, FALL_LOOP, vec2f(4.1, 10.1), vec2f(11.9,37.7)) - 0.5;
    let p = source + vec2f(0.058, -0.019) * roll;
    let fold = sheet_noise(p, FALL_LOOP, vec2f(11.2, 31.7), vec2f(7.5)) - 0.5;
    let q = p + vec2f(0.037,0.005) * fold;
    let ripple = sheet_noise(q, FALL_LOOP, vec2f(38.1, 87.6), vec2f(17.2,11.3)) - 0.5;
    let aa = max(footprint.x, footprint.y * 3.4);
    let grain = (sheet_noise(q, FALL_LOOP, vec2f(91.4, 154.7), vec2f(34.1,8.2)) - 0.5)
        * (1.0 - smoothstep(0.006,0.024,aa));
    let wisp = (sheet_noise(q + vec2f(0.012,0.004) * ripple, FALL_LOOP,
        vec2f(103.7,311.2),vec2f(7.21,6.42)) - 0.5) * (1.0 - smoothstep(0.005,0.027,aa));
    let rough = 0.59 * roll + 0.62 * fold + 0.59 * ripple + 0.63 * grain + 0.34 * wisp;
    let side = 1.0 - x * x;
    let lace = smoothstep(0.06,0.58,side + 0.55 * rough);
    let holes = smoothstep(-0.74,-0.27,rough + 0.22 * side + 0.22 * fraction);
    let wet = smoothstep(0.01, 0.69, fraction + rough * (1.0 - fraction) * 1.24);
    let runs = input.detail * length(input.velocity_along.xyz);
    let broken = max(0.25, 0.91 + roll + 0.9 * fold + ripple + 0.7 * grain);
    let reach = min(0.24, 0.37 * (runs.x + runs.y));
    let settle = min(0.074 + 1.44 * thickness, reach);
    let foot = smoothstep(0.001, settle * broken + 0.002, runs.x);
    let lip = smoothstep(0.001, 0.014 + reach * max(0.24, 1.74 - 0.44 * broken), runs.y);
    let beam = smoothstep(0.01,0.52,fraction + 0.29 * rough) * smoothstep(0.0002,0.0027,thickness);
    let density = foot * lip * beam * holes * lace * wet * receiving_fade(input,0.023);
    if density < 0.01 { discard; }
    let eye = normalize(view.camera_xyz_time.xyz - point);
    let tangent = normalize(input.velocity_along.xyz + vec3f(0.0,-1e-6,0.0));
    let axis = normalize(cross(input.receiving, tangent) + vec3f(1e-6,0.0,0.0));
    let base = normalize(select(-folded,folded,dot(input.receiving,folded) >= 0.0) + input.receiving * 1e-12);
    let bevel = x * min(1.0, 0.82 * thickness / input.discharge.x);
    let displacement = axis * (bevel + 0.63 * fold + 0.48 * ripple + 0.52 * grain)
        + tangent * (0.26 * roll - 0.41 * fold + 0.52 * ripple - 0.34 * grain);
    let n = normalize(0.51 * base + 0.49 * input.receiving + displacement);
    let normal = select(-n,n,dot(n,eye) >= 0.0);
    let nv = abs(dot(n,eye));
    let bubbles = smoothstep(0.11, 1.14, 0.14 + rough + 0.46 * (1.0 - fraction));
    // The projected section is elliptical. Refract into it before
    // computing the path length. Sum internal reflections from both
    // free surfaces, including attenuation on every traversal.
    let inside = sqrt(1.0 - (1.0 - nv * nv) / (1.333 * 1.333));
    let chord = (4.0 / 3.14159265) * sqrt(max(side,0.0)) * thickness / inside;
    let through = exp(-7.3 * chord - 2.37 * bubbles);
    let fresnel = water_fresnel(nv) * (1.0 - 0.82 * bubbles);
    let bounce = fresnel * through;
    let paths = (1.0 - fresnel) / max(0.000001,1.0 - bounce * bounce);
    let reflection = fresnel + paths * (1.0 - fresnel) * bounce * through;
    let bulk = paths * (1.0 - through) * (1.0 + bounce);
    let extent = reflection + bulk;
    let portion = density * extent;
    // Share optical thickness across the overlap, keeping opaque
    // returns on a steady route opaque.
    var alpha = portion;
    if input.on_rock < 1.0 {
        alpha = 1.0 - pow(max(0.0001,1.0-portion),input.on_rock);
    }
    if alpha < 0.01 { discard; }
    let sun = environment_sun_direction();
    let direct = fall_beam(point);
    let diff = (environment_diffuse(normal) + direct * (0.24 * max(0.0,sun.y) + 0.56 * max(0.0,dot(normal,sun)))) / 3.14159265;
    let reflected = environment_reflection(reflect(-eye,normal),0.17 + 0.33 * bubbles,nv).radiance;
    let white = vec3f(0.76,0.88,0.92) * (0.84 + 0.41 * ripple + 0.58 * grain + 0.53 * wisp);
    let body = diff * mix(vec3f(0.019,0.092,0.114),white,bubbles);
    let glint = pow(max(dot(reflect(-sun,normal),eye),0.0),211.0) * (0.32 - 0.27 * bubbles);
    let light = (reflected * reflection + direct * glint + body * bulk) / extent;
    let fog = environment_aerial(point,input.clip.xy * view_aux.viewport_inv_viewport.zw);
    let colour = (light * fog.transmission + fog.scatter) * environment_storage_scale();
    return FallOutput(vec4f(colour,alpha),fall_motion(point,input.motion),alpha);
}
