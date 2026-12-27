struct FallBand {
    cycles: vec4f,
    across: vec4f,
    weight: vec4f,
}

struct FallFrame {
    clock: vec4f,
    wind: vec4f,
    bands: array<FallBand, 2>,
}
@group(3) @binding(0) var<uniform> fall_frame: FallFrame;

struct SheetVertex {
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) world_time: vec4<f32>,
    @location(1) velocity_along: vec4<f32>,
    @location(2) discharge: vec4<f32>,
    @location(3) across_fraction: vec4<f32>,
    @location(4) edge: f32,
    @location(5) receiving: vec3<f32>,
    @location(6) foam: vec2<f32>,
    @location(7) motion: vec3f,
    @location(8) on_rock: f32,
}

fn sheet_age(age: f32) -> f32 { return age - floor(age / FALL_LOOP) * FALL_LOOP; }

// The same release drives the plunge after the local time of flight.
fn packet_band(u: f32, clock: f32, band: FallBand) -> f32 {
    let phase = band.cycles * clock + band.across * u;
    return dot(band.weight, sin(6.28318530718 * fract(phase)));
}

fn fall_packet(u: f32, birth: f32) -> f32 {
    let clock = birth / FALL_LOOP;
    let broad = u + 0.31 * sin(2.31 * u);
    let tight = u + 0.073 * sin(8.65 * u);
    return packet_band(broad, clock, fall_frame.bands[0]) + packet_band(tight, clock, fall_frame.bands[1]);
}

fn fold_weight(fraction: f32) -> f32 {
    let departure = smoothstep(0.025, 0.38, fraction);
    let contact = 1.0 - smoothstep(0.77, 1.0, fraction);
    return departure * contact;
}

fn sheet_fold(lip: f32, birth: f32, across: vec2<f32>) -> vec3<f32> {
    // Low-frequency rolls survive acceleration. The same coherent
    // release drives the wave below, delayed by the path's flight time.
    let parcel = sheet_noise(vec2(lip, birth), FALL_LOOP, vec2(0.82, 3.2), vec2(8.4, 0.0));
    let fold = 0.22 * clamp(3.21 * fall_packet(lip, birth) + 1.3 * (parcel - 0.5), -1.0, 1.0);
    return fold * vec3(-across.y, 0.0, across.x);
}

// In the shelter of the sheet only a share of the free wind reaches
// the impact zone. Fine spray follows it sooner than heavy droplets.
fn spray_offset(t: f32, lifetime: f32, initial: vec3f, drag: f32) -> vec3f {
    let wind = fall_frame.wind.xyz * 0.32;
    let travel = (1.0 - exp(-drag * t)) / drag;
    return wind * t + (initial - wind) * travel + vec3(0.0, 4.905 * t * (lifetime - t), 0.0);
}

fn splash_vertex(world_time: vec4<f32>, velocity_along: vec4<f32>, discharge: vec4<f32>,
    across_fraction: vec4<f32>, contact: vec4f) -> SheetVertex {
    let seed = vec2(velocity_along.w * 23.71, discharge.z);
    let mist = discharge.z < FALL_CONTACT_DROPS;
    let rock = across_fraction.y < -1.1;
    // The short dense splash folds back on itself. Smaller droplets
    // retain more of the incident speed above this turbulent layer.
    let crown = !mist && discharge.z < select(4.0, 1.83, rock) * FALL_CONTACT_DROPS;
    let normal = select(vec3(0.0, 1.0, 0.0), contact.xyz, rock);
    let speed = max(0.01, -dot(velocity_along.xyz, normal));
    let thickness = 1.0 - exp(-64.0 * discharge.w);
    let entrained = smoothstep(0.50, select(5.2,3.8,rock), speed) * sqrt(thickness);
    let fraction = mix(0.12, select(0.64, 0.36, crown), noise_hash(seed + vec2(7.0))) * (0.50 + 0.50 * entrained);
    // A parcel launched at v lands after 2v/g. Quantise the return
    // period to close the loop without resetting the particle field.
    let airtime = clamp(2.0 * speed * fraction / 9.81, 0.10, 0.98);
    let cycles = round(FALL_LOOP / airtime);
    let frequency = cycles / FALL_LOOP;
    let lifetime = 1.0 / frequency;
    let clock = (fall_frame.clock.x - world_time.w) * frequency + noise_hash(seed + vec2(3.0));
    let cycle = floor(clock) - floor(clock / cycles) * cycles;
    let phase = fract(clock);
    let random = noise_hash(seed + vec2(17.0, cycle));
    let kick = noise_hash(seed + vec2(cycle, 32.0));
    let axis = across_fraction.xz;
    let across = vec3(axis.x, 0.0, axis.y);
    let face = vec3(-axis.y, 0.0, axis.x);
    let outward = select(-face, face, dot(face, velocity_along.xyz) >= 0.0);
    let source = world_time.xyz + select(outward * mix(0.013, 0.12, kick), 0.018 * normal, rock);
    let foam = fall_foam(source.xz);
    let drag = select(0.55, 2.7, mist);
    let jet = velocity_along.xyz + speed * normal;
    var ejection = (outward * mix(0.07, 0.27, kick) + across * (random - 0.5) * 0.31)
        * min(10.0, speed) * select(1.0, 0.52, crown);
    if rock {
        // A small returning crown follows the tangent. The fast
        // fraction leaves in a broader fan around the point of impact.
        let fan = (random - 0.5) * across + (kick - 0.44) * outward;
        ejection = 0.45 * jet + speed * (0.23 * normal + fan * select(0.96,0.42,crown));
        ejection.y = 0.0;
    }
    let t = phase * lifetime;
    let offset = spray_offset(t, lifetime, ejection, drag);
    let pool_height = select(clamp(wake_at(source.xz, 0.0).x, -0.42, 0.42), 0.0, rock);
    let centre = source + offset + vec3(0.0, pool_height, 0.0);
    let eye = normalize(view.camera_xyz_time.xyz - centre);
    let climb = ejection + vec3(0.0, 4.905 * (lifetime - 2.0 * t), 0.0);
    let right = normalize(cross(eye, climb) + vec3(1e-6, 0.0, 0.0));
    let up = cross(right, eye);
    let index = u32(across_fraction.w);
    let corner = vec2(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    let size = select(mix(0.014, 0.044, random), mix(0.066, 0.18, random) * (0.72 + 0.29 * phase), crown);
    let radius = select(size, mix(0.12, 0.25, random) * (0.74 + phase), mist)
        * mix(0.25, 1.0, entrained) * select(1.0, select(0.86, 0.66, crown), rock);
    let point = centre + radius * (right * corner.x + up * corner.y * select(1.7, 1.05, mist || crown));
    let world = vec4(point, phase);
    let last = spray_offset(max(0.0, t - fall_frame.clock.y), lifetime, ejection, drag);
    let last_height = select(clamp(wake_at(source.xz, -fall_frame.clock.y).x, -0.42, 0.42), 0.0, rock);
    let motion = offset - last + vec3(0.0, pool_height - last_height, 0.0);
    return SheetVertex(view.view_proj * vec4(point, 1.0), world, velocity_along,
        vec4(random, kick, entrained * select(1.0, thickness, crown), select(select(0.0, 2.0, crown), 1.0, mist)),
        vec4(corner.x, -1.0, corner.y, phase), 0.0, vec3(0.0), foam, motion, 0.0);
}

// The depth sets the scale of the standing roll above the lip. The
// advected part rides over it, then stretches away along the fall.
fn lip_roll(along: f32, departure: f32, station: f32, depth: f32, axis: vec2f) -> vec3f {
    let crest = smoothstep(-1.0, -0.24, station) * (1.0 - smoothstep(0.0, 0.39, station));
    let boil = sheet_noise(vec2(along, departure), FALL_LOOP, vec2(1.34, 3.19), vec2(3.1, 21.3));
    let eddy = sheet_noise(vec2(along, departure), FALL_LOOP, vec2(2.42, 4.77), vec2(11.9, 8.3));
    let ridge = foam_noise(vec2(along * 0.63, 23.7));
    let load = fall_packet(along, departure);
    let lift = 0.15 + 0.71 * ridge + 0.55 * (boil - 0.5) + 0.33 * (eddy - 0.5) + 1.16 * load;
    let sweep = 0.62 * (ridge - 0.5) + 0.36 * (eddy - 0.5) + 0.78 * load;
    let amplitude = min(0.25, depth) * crest;
    return amplitude * vec3(-axis.y * sweep, lift, axis.x * sweep);
}

@vertex fn sheet_vertex(
    @location(0) world_time: vec4<f32>,
    @location(1) velocity_along: vec4<f32>,
    @location(2) discharge: vec4<f32>,
    @location(3) across_fraction: vec4<f32>,
    @location(4) edge_receiver: vec4<f32>,
) -> SheetVertex {
    let is_splash = across_fraction.y < 0.0 && across_fraction.y > -1.5;
    if is_splash { return splash_vertex(world_time, velocity_along, discharge, across_fraction, edge_receiver); }
    let birth = sheet_age(fall_frame.clock.x - world_time.w);
    let station = across_fraction.w;
    let last = station - length(velocity_along.xyz) * fall_frame.clock.y / max(0.001, across_fraction.y);
    let free = (1.0 - edge_receiver.w) * (1.0 + min(discharge.z, 0.0));
    let wave = sheet_fold(velocity_along.w, birth, across_fraction.xz) * free;
    var position = world_time.xyz + fold_weight(station) * wave;
    var motion = (fold_weight(station) - fold_weight(last)) * wave;
    if last < 0.39 {
        let roll = lip_roll(velocity_along.w, birth, station, discharge.w, across_fraction.xz);
        position += roll * free;
        motion += (roll - lip_roll(velocity_along.w, birth, last, discharge.w, across_fraction.xz)) * free;
    }
    var receiving_motion = 0.0;
    var receiving_level = edge_receiver.y;
    var foam = vec2(0.0);
    if edge_receiver.z > 0.5 && across_fraction.w > 0.63 {
        // Follow the same interaction height as the receiving surface. Only
        // the optical contact moves; source locations stay on the fall record.
        let contact = select(0.0, smoothstep(0.63, 1.0, across_fraction.w), edge_receiver.z > 1.5);
        let height = clamp(wake_at(position.xz, 0.0).x, -0.42, 0.42);
        let previous = clamp(wake_at(position.xz, -fall_frame.clock.y).x, -0.42, 0.42);
        position.y += contact * height;
        receiving_level += height;
        receiving_motion = contact * (height - previous);
        foam = fall_foam(position.xz);
    }
    let world = vec4(position, world_time.w);
    return SheetVertex(view.view_proj * vec4(world.xyz, 1.0), world, velocity_along,
        vec4f(discharge.xy, max(discharge.z, 0.0), discharge.w), across_fraction, edge_receiver.x, vec3(receiving_motion, position.y - receiving_level, edge_receiver.z),
        foam, motion, edge_receiver.w);
}

struct FallOutput {
    @location(0) colour: vec4<f32>,
    @location(1) motion: vec2<f32>,
    @location(2) reactive: f32,
}

fn fall_motion(point: vec3<f32>, displacement: vec3<f32>) -> vec2<f32> {
    let now = view.unjittered_view_proj * vec4(point, 1.0);
    let previous = view.previous_view_proj * vec4(point - displacement, 1.0);
    let motion = (previous.xy / previous.w - now.xy / now.w)
        * vec2(0.5, -0.5) * view_aux.viewport_inv_viewport.xy;
    return select(motion, vec2(65504.0), fall_frame.clock.z > 0.5);
}

fn splash_shade(input: SheetVertex) -> FallOutput {
    let phase = input.across_fraction.w;
    let corner = input.across_fraction.xz;
    let q = corner + input.discharge.xx * 29.0;
    let mist = foam_noise(q * 4.5 + phase * 1.5);
    let scatter = foam_noise(q * 16.3 + mist * 1.9);
    let lobes = 0.64 + 0.53 * mist;
    let support = 1.0 - smoothstep(0.06, lobes, dot(corner, corner));
    let alive = smoothstep(0.0, 0.15, phase) * (1.0 - smoothstep(0.69, 1.0, phase));
    let foam_gain = 0.80 + 0.20 * smoothstep(0.04, 0.50, input.foam.x + input.foam.y);
    let cloud = 0.56 * mist + 0.44 * scatter;
    let beads = smoothstep(0.55, 0.79, cloud) * 0.96;
    let spray = 0.13 * smoothstep(0.10, 0.81, cloud);
    let turning = smoothstep(0.33, 0.68, cloud) * (0.46 + 0.38 * scatter);
    let density = select(mix(beads, spray, input.discharge.w), turning, input.discharge.w > 1.5);
    var alpha = input.discharge.z * support * alive * foam_gain
        * density * receiving_fade(input, 0.064);
    if input.across_fraction.y < -1.5 {
        // Keep a dense moving core and a rough, diffuse outer spray.
        // Fine drops share the cloud without acquiring a hard rim.
        let d = dot(corner, corner) + 0.43 * (mist - 0.5);
        let rim = 1.0 - smoothstep(0.08, 0.91, d);
        let mass = mix(0.035 + 0.32 * rim * cloud + 0.15 * scatter * scatter, 0.135 * cloud, input.discharge.w);
        alpha = min(1.0, input.discharge.z * rim * mass) * receiving_fade(input, 0.018);
    }
    if alpha < 0.012 { discard; }
    let up = vec3(0.0, 1.0, 0.0);
    let point = input.world_time.xyz;
    let direct = fall_beam(point) * max(0.0, environment_sun_direction().y);
    let shade = select(1.0, 0.29 + 0.72 * mist + 0.15 * input.discharge.x, input.across_fraction.y < -1.5);
    let foam = shade * (environment_diffuse(up) + direct) * vec3(0.78, 0.89, 0.93) / 3.14159265;
    let air = environment_aerial(point, input.clip.xy * view_aux.viewport_inv_viewport.zw);
    let colour = (foam * air.transmission + air.scatter) * environment_storage_scale();
    return FallOutput(vec4(colour, alpha), fall_motion(point, input.motion), alpha);
}

// A broken column transfers optical coverage to the moving drops.
// Use its local thickness and age so a thicker stream tears later.
fn detached_share(ratio: f32, time: f32) -> f32 {
    return (1.0 - smoothstep(0.035, 0.42, ratio)) * smoothstep(0.063, 0.225, time);
}

// The independent variables of a falling film are distance along the
// ledge and departure time. The solver already integrates the flight
// time. A knot therefore stretches as the flow accelerates, without
// sliding across its neighbours when the launch speed changes.
fn curtain_shade(input: SheetVertex, solid: bool, look: vec3f, birth: f32, pixel: vec2f, packet: f32, folded: vec3f) -> FallOutput {
    let point = input.world_time.xyz;
    let u = input.velocity_along.w;
    let fraction = input.across_fraction.w;
    let phase = vec2(u, birth);
    // Turbulence leaves the lip in groups. Capillary structure has a
    // shorter lifetime than a roll, so the two scales stretch differently.
    let sweep = sheet_noise(phase, FALL_LOOP, vec2(0.92, 3.3), vec2(3.1, 21.3)) - 0.5;
    let drift = sheet_noise(phase, FALL_LOOP, vec2(1.62, 6.3), vec2(13.71, 7.5)) - 0.5;
    let warped = phase + vec2(0.23 * sweep + 0.08 * drift + 0.19 * packet, 0.035 * drift - 0.036 * sweep);
    let parcel = sheet_noise(warped, FALL_LOOP, vec2(3.2, 11.6), vec2(8.6, 3.7)) - 0.5;
    let fold = warped + vec2(0.067 * parcel, 0.009 * parcel);
    let wave = sheet_noise(fold, FALL_LOOP, vec2(7.7, 27.1), vec2(21.3, 5.2)) - 0.5;
    let grain = sheet_noise(fold + vec2(0.052,0.008) * wave, FALL_LOOP, vec2(13.8, 77.3), vec2(7.5, 15.7)) - 0.5;
    let grit = sheet_noise(fold + vec2(0.029 * grain, 0.004 * wave), FALL_LOOP,
        vec2(41.2, 182.3), vec2(13.7, 1.4)) - 0.5;
    let aa = max(pixel.x, pixel.y * 4.7);
    let fine = grain * (1.0 - smoothstep(0.025, 0.08, aa))
        + 0.66 * grit * (1.0 - smoothstep(0.009, 0.03, aa));
    let channel = foam_noise(vec2(0.92 * u + 0.23 * drift, 23.7)) - 0.5;
    let billow = 0.47 * channel + 0.51 * packet + 0.48 * sweep + 0.44 * drift + 0.48 * parcel;
    let turbulence = billow + wave * 0.45 + fine * 0.52;
    let air = input.discharge.y;
    let local = clamp(air + 0.28 * turbulence, 0.0, 1.0);
    let taper = smoothstep(-1.0, -0.81, fraction);
    let thickness = input.discharge.w;
    let ratio = thickness / FALL_TEAR;
    let turn = smoothstep(0.05, 0.55, ratio);
    var wet = 1.0;
    var chord = thickness;
    var bevel = 0.0;
    if ratio < 2.2 {
        // The rough ledge concentrates thin films where neighbouring
        // parcels leave together. Breakup sheds successively smaller
        // droplets, still moving on their own time of flight.
        let ledge = foam_noise(vec2(1.7 * u + 0.32 * sweep, 34.0)) - 0.5;
        let load = 0.69 * ledge + 0.81 * turbulence + 0.23 * fine;
        let torn = smoothstep(-0.02, 0.83, ratio + load);
        let film = mix(torn, 1.0, smoothstep(0.75, 1.72, ratio));
        let gather = smoothstep(-0.62, 0.10, fraction);
        let spray = sheet_noise(phase, FALL_LOOP, vec2(37.1, 92.4), vec2(7.7, 45.8)) - 0.5;
        let breakup = max(input.on_rock, smoothstep(0.01, 0.67, air));
        let cluster = 0.48 * ledge + 0.39 * drift + 0.64 * parcel + 0.65 * wave + 0.87 * fine;
        let jet = smoothstep(0.28, 0.66, cluster + 0.53 * sqrt(ratio));
        let separated = smoothstep(0.29, 0.67, cluster * 0.46 + spray + 0.64 * fine + 0.48 * sqrt(ratio));
        let unresolved = smoothstep(0.0025, 0.013, pixel.y);
        let drops = mix(jet, mix(separated, jet * 0.57, unresolved), breakup);
        let amount = smoothstep(0.0, 0.011, ratio);
        wet = mix(amount, mix(drops * amount, film, turn), gather);
        let radius = sqrt(0.13 * thickness / 3.14159265);
        chord = mix(thickness, radius * (1.2 + 0.8 * drops), gather * (1.0 - turn));
        bevel = (1.45 * grain + spray * 0.71) * gather * (1.0 - turn);
    }
    let rivulet = max(0.0, -turbulence + wave * 0.5);
    let gaps = 1.0 - smoothstep(0.55, 1.02, rivulet);
    let edge = 1.0 - smoothstep(0.22, 1.0, input.edge + turbulence * 0.27);
    // Each arriving parcel turns over at a different height as it
    // meets the aerated cushion. Leave room for the returning spray.
    let plunge = (1.0 - exp(-31.0 * thickness)) * smoothstep(1.0, 6.0, -input.velocity_along.y);
    let boil = max(0.0, 0.34 + 0.52 * turbulence + 0.45 * sweep + 0.33 * grain);
    let cushion = 0.55 * plunge * boil;
    let foot = select(1.0 - smoothstep(0.92, 1.0, fraction),
        smoothstep(-0.065 + 0.32 * cushion, 0.10 + cushion, input.receiving.y), input.receiving.z > 0.5);
    let cover = taper * wet * edge * foot * mix(1.0, gaps, smoothstep(0.12, 0.55, air));
    // Bubbles enter in the moving troughs and the breaking shoulders.
    // A thick, quiet part remains optically deep beside a frothy fold.
    let breaking = smoothstep(-0.15, 1.06, air * 0.79 + turbulence + 0.17 * parcel);
    let reach = smoothstep(-0.02, 0.43, fraction + 0.18 * sweep + 0.09 * parcel);
    let entrained = reach * (0.25 * air + (0.60 + 0.08 * air) * breaking);
    let aeration = mix(0.36, 1.0, smoothstep(0.003, 0.020, thickness)) * clamp(entrained * (0.94 + 0.19 * drift + 0.16 * wave)
        * (1.0 - 0.36 * (1.0 - smoothstep(0.27, 1.0, ratio)) * turn), 0.0, 1.0);
    // The rolling approach still rests on submerged ground. Only as
    // the sheet leaves the lip does it present a second free surface
    // and begin to scatter strongly against the air behind it.
    let free = smoothstep(-0.14, 0.23, fraction + 0.065 * sweep);
    let optical_depth = chord * mix(1.05, 12.0, free);
    let density = 1.0 - exp(-optical_depth - 2.7 * aeration);
    // Hand off to volume parcels as the film leaves its support.
    let attached = 1.0 - smoothstep(0.018, 0.22 + 0.19 * parcel + 0.068 * wave, input.discharge.z);
    let detached = detached_share(ratio, input.world_time.w) * (1.0 - input.on_rock);
    // The projected film takes over at the swept hit. The mesh beyond
    // it joins unrelated contact points and has no physical surface.
    let support = 1.0 - smoothstep(0.52, 1.0, input.on_rock);
    let coverage = cover * attached * (1.0 - 0.81 * detached) * support;
    let core = coverage * density > 0.52 && fraction > -0.71;
    if coverage < 0.008 || (solid && !core) { discard; }
    let width = mix(0.004, mix(0.035, 0.008, input.on_rock), free);
    let area = coverage * strand_clearance(input, width, core);
    if area < 0.008 { discard; }
    if solid { return FallOutput(vec4(0.0, 0.0, 0.0, area * density), vec2(0.0), 0.0); }

    let across = vec3(input.across_fraction.x, 0.0, input.across_fraction.z);
    let velocity = input.velocity_along.xyz;
    let tangent = normalize(velocity + vec3(0.0, -1e-6, 0.0));
    let normal = normalize(cross(across, tangent) + vec3(0.0, 0.0, 1e-6));
    // Resolve capillary ripples along the path as well as across it.
    // The shortest waves disappear when the pixel covers a whole crest.
    let surface = vec2(u + 0.021 * wave + 0.057 * parcel, birth + 0.003 * fine + 0.011 * parcel);
    let ripple = (sheet_noise(surface, FALL_LOOP, vec2(42.4, 97.8), vec2(6.7, 24.9)) - 0.5)
        * (1.0 - smoothstep(0.009, 0.029, aa));
    let capillary = (sheet_noise(surface, FALL_LOOP, vec2(112.6, 223.1), vec2(15.7, 11.4)) - 0.5)
        * (1.0 - smoothstep(0.003, 0.011, aa));
    let slope = across * (0.31 * ripple + 0.39 * capillary + 0.34 * parcel + 0.32 * wave - 0.18 * drift + 0.54 * fine + 1.2 * bevel)
        + tangent * (0.21 * sweep - 0.16 * wave + 0.31 * fine + 0.38 * ripple - 0.41 * capillary);
    // A rough bed excites capillary waves across the flow as well
    // as along it. Retain their metre scale as the current speeds up.
    var rough = vec3(0.0);
    if free < 1.0 {
        let q = vec2(u, input.world_time.w * input.discharge.x);
        let short = sheet_noise(vec2(q.x + 0.28 * q.y, birth), FALL_LOOP,
            vec2(15.71, 19.3), vec2(16.7, 0.47));
        let shear = foam_grain(q * 7.6 + vec2(4.3,1.2) + 0.53 * short).yz;
        let speed = smoothstep(0.13, 1.21, input.discharge.x);
        rough = (0.26 + 0.21 * speed + 0.21 * wave) * (across * shear.x + tangent * shear.y)
            * (1.0 - free) * (1.0 - smoothstep(0.046, 0.16, pixel.x));
    }
    let smooth_face = select(-normal, normal, dot(normal, look) >= 0.0);
    let facing = normalize(select(-folded, folded, dot(folded, look) >= 0.0) + vec3f(1e-14));
    let base = normalize(mix(smooth_face, facing, 0.42 + 0.3 * free));
    let face = normalize(base + slope + rough);
    let nv = clamp(dot(face, look), 0.0, 1.0);
    let fresnel = water_fresnel(nv);
    let reflected = environment_reflection(reflect(-look, face), 0.156 + 0.29 * local, nv).radiance;
    let sun = environment_sun_direction();
    let direct = fall_beam(point);
    let diffuse = environment_diffuse(vec3(0.0, 1.0, 0.0));
    let lit = (diffuse + direct * max(0.0, sun.y)) / 3.14159265;
    let curtain = lit * vec3(0.018, 0.093, 0.108) * (0.72 + 0.43 * turbulence);
    let polish = 1.0 - 0.79 * aeration;
    var glint = pow(max(dot(reflect(-sun, face), look), 0.0), 272.0) * 0.32 * direct * polish;
    if free < 1.0 && face.y > 0.0 {
        // The last part of the stream and the approach share the sun
        // disc and slope distribution. Roll the highlight onto the
        // steeper sheet as it leaves the shelf.
        let unresolved = 0.003 + 0.010 * smoothstep(0.003, 0.063, pixel.x);
        let moments = vec3(unresolved, 0.0, unresolved);
        let glitter = solar_glitter(-face.xz / max(face.y, 0.1), moments, look, sun, fall_frame.clock.w);
        glint = mix(min(48.0, glitter) * direct, glint, free);
    }
    // Fresnel acts on the interface even when a very short path
    // absorbs almost nothing. Return straight alpha after composing
    // reflection, body colour and the transmitted background separately.
    let reflection = fresnel * (1.0 - aeration);
    let through = (1.0 - reflection) * (1.0 - density);
    let coupling = mix(1.0 / (1.333 * 1.333), 1.0, free);
    let bed = mix(coupling, 1.0, input.on_rock);
    let extinction = 1.0 - bed * through;
    let alpha = area * extinction;
    if alpha < 0.008 { discard; }
    let sunlit = max(0.0, dot(face, sun));
    let skylight = 0.59 + 0.32 * face.y;
    let shadow = smoothstep(-0.34, 0.15, packet + 0.69 * sweep - 0.36 * wave + 0.42 * base.y);
    let scattered = (diffuse * skylight + direct * (0.23 * max(0.0, sun.y) + (0.11 + 0.52 * sunlit) * shadow)) / 3.14159265;
    let bubbles = scattered * vec3(0.73, 0.88, 0.96)
        * (0.93 + 0.38 * turbulence + 0.35 * fine + 0.31 * ripple + 0.26 * capillary);
    let body = mix(curtain, bubbles, aeration);
    let radiance = (reflection * reflected + (1.0 - reflection) * density * body
        + glint * (1.0 - aeration)) / extinction;
    let fog = environment_aerial(point, input.clip.xy * view_aux.viewport_inv_viewport.zw);
    let colour = (radiance * fog.transmission + fog.scatter) * environment_storage_scale();
    let motion = velocity * fall_frame.clock.y + input.motion + vec3(0.0, input.receiving.x, 0.0);
    return FallOutput(vec4(colour, alpha), fall_motion(point, motion), aeration * alpha);
}

fn sheet_shade(input: SheetVertex, solid: bool) -> FallOutput {
    let lip = input.velocity_along.w;
    let footprint = fwidth(vec2(lip, input.world_time.w));
    let folded = cross(dpdx(input.world_time.xyz), dpdy(input.world_time.xyz));
    if input.across_fraction.y < 0.0 {
        if solid { discard; }
        if input.across_fraction.y < -2.5 { return film_shade(input); }
        return splash_shade(input);
    }
    let point = input.world_time.xyz;
    let look = normalize(view.camera_xyz_time.xyz - point);
    let birth = sheet_age(fall_frame.clock.x - input.world_time.w);
    return curtain_shade(input, solid, look, birth, footprint, fall_packet(lip, birth), folded);
}

@fragment fn sheet_thin(input: SheetVertex) -> FallOutput {
    return sheet_shade(input, false);
}
@fragment fn sheet_solid(input: SheetVertex) -> FallOutput {
    return sheet_shade(input, true);
}
