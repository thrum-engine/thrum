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
    // Advected slope for sheets, time to and from contact for fans,
    // parcel size for drops, surface foam for the splash at the foot.
    @location(6) detail: vec2f,
    @location(7) motion: vec3f,
    @location(8) on_rock: f32,
}

fn sheet_age(age: f32) -> f32 { return age - floor(age / FALL_LOOP) * FALL_LOOP; }

// The same release drives the plunge after the local time of flight.
fn packet_band(u: f32, clock: f32, band: FallBand, warp: vec2f) -> vec3f {
    let bend = warp.y * u;
    let along = u + warp.x * sin(bend);
    let phase = 6.28318530718 * fract(band.cycles * clock + band.across * along);
    let slopes = 6.28318530718 * band.weight * cos(phase);
    let du = dot(slopes, band.across) * (1.0 + warp.x * warp.y * cos(bend));
    return vec3f(dot(band.weight,sin(phase)), du, dot(slopes,band.cycles) / FALL_LOOP);
}

// Pressure and its derivatives in metres of lip and seconds of release.
fn fall_wave(u: f32, birth: f32) -> vec3f {
    let clock = birth / FALL_LOOP;
    return packet_band(u, clock, fall_frame.bands[0], vec2f(0.31,2.31))
        + packet_band(u, clock, fall_frame.bands[1], vec2f(0.073,8.65));
}

fn fall_packet(u: f32, birth: f32) -> f32 {
    return fall_wave(u,birth).x;
}

fn fold_weight(fraction: f32) -> f32 {
    let departure = smoothstep(0.025, 0.38, fraction);
    let contact = 1.0 - smoothstep(0.77, 1.0, fraction);
    return departure * contact;
}

// Carry the moving slope across triangle boundaries. Limit the largest
// folds smoothly so their normal comes to rest at the crest.
fn sheet_fold(lip: f32, birth: f32) -> vec3f {
    let parcel = sheet_sample(vec2f(lip, birth), FALL_LOOP, vec2f(0.82, 3.2), vec2f(8.4, 0.0));
    let wave = 3.21 * fall_wave(lip,birth) + 1.3 * (parcel - vec3f(0.5,0.0,0.0));
    let square = wave.x * wave.x;
    let k = inverseSqrt(sqrt(1.0 + square * square));
    return 0.22 * k * vec3f(wave.x,wave.yz * (k*k) * (k*k));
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
    // Each launch has a stable time even as the gauge changes.
    // The local head determines the flight within its release interval.
    let sample = noise_hash(seed + vec2(7.0));
    let interval = select(mix(0.41,0.82,sample),mix(0.88,1.34,sample),mist);
    let cycles = round(FALL_LOOP / interval);
    let frequency = cycles / FALL_LOOP;
    let clock = fall_frame.clock.x * frequency + noise_hash(seed + vec2(3.0));
    let cycle = floor(clock) - floor(clock / cycles) * cycles;
    let t = fract(clock) / frequency;
    let random = noise_hash(seed + vec2(17.0, cycle));
    let kick = noise_hash(seed + vec2(cycle, 32.0));
    let birth = sheet_age(fall_frame.clock.x - world_time.w - t);
    let pulse = clamp(1.0 + 1.87 * fall_packet(velocity_along.w, birth), 0.42, 1.63);
    // Dynamic pressure over the incoming thickness sets the radius
    // of the disturbed water. Its response is strongest at a crest.
    let head = min(0.84, speed * sqrt(max(0.0,discharge.w) / 9.81));
    let fraction = mix(0.14, select(0.63,0.42,crown), sample);
    let launch = speed * fraction * mix(0.53,1.0,entrained) * sqrt(pulse);
    let lifetime = min(1.0 / frequency, max(0.05, 2.0 * launch / 9.81));
    let phase = t / lifetime;
    if phase >= 1.0 {
        var gone: SheetVertex;
        gone.clip = vec4f(0.0,0.0,-1.0,1.0);
        return gone;
    }
    let axis = across_fraction.xz;
    let across = vec3(axis.x, 0.0, axis.y);
    let face = vec3(-axis.y, 0.0, axis.x);
    let outward = select(-face, face, dot(face, velocity_along.xyz) >= 0.0);
    let toe = (0.046 + head * mix(0.1,0.68,kick)) * outward;
    let source = world_time.xyz + select(toe,0.018 * normal,rock);
    var foam = vec2f(0.0);
    var pool_height = 0.0;
    var last_height = 0.0;
    if !rock {
        foam = fall_foam(source.xz);
        pool_height = clamp(wake_at(source.xz, 0.0).x, -0.42, 0.42);
        last_height = clamp(wake_at(source.xz, -fall_frame.clock.y).x, -0.42, 0.42);
    }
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
    let offset = spray_offset(t, lifetime, ejection, drag);
    let centre = source + offset + vec3(0.0, pool_height, 0.0);
    let eye = normalize(view.camera_xyz_time.xyz - centre);
    let climb = ejection + vec3(0.0, 4.905 * (lifetime - 2.0 * t), 0.0);
    let right = normalize(cross(eye, climb) + vec3(1e-6, 0.0, 0.0));
    let up = cross(right, eye);
    let index = u32(across_fraction.w);
    let corner = vec2(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    let size = select(mix(0.011,0.041,random), mix(0.067,0.19,random) * (0.59 + 0.54 * phase), crown);
    let contact_size = select(mix(0.016,0.048,random), (0.085 + 0.68 * head) * mix(0.52,1.23,random), crown);
    let initial_radius = select(contact_size, size * select(0.86,0.66,crown), rock);
    let fog = select((0.132 + 0.91 * head) * (0.48 + 0.82 * phase), 0.19 * (0.61 + phase), rock);
    let radius = select(initial_radius,fog,mist) * mix(0.25,1.0,entrained) * sqrt(pulse);
    let point = centre + radius * (right * corner.x + up * corner.y * select(1.7, 1.05, mist || crown));
    let world = vec4(point, phase);
    let last = spray_offset(max(0.0, t - fall_frame.clock.y), lifetime, ejection, drag);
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
    let slopes = sheet_fold(velocity_along.w, birth) * free;
    let wave = slopes.x * vec3f(-across_fraction.z,0.0,across_fraction.x);
    var position = world_time.xyz + fold_weight(station) * wave;
    var motion = (fold_weight(station) - fold_weight(last)) * wave;
    if last < 0.39 {
        let roll = lip_roll(velocity_along.w, birth, station, discharge.w, across_fraction.xz);
        position += roll * free;
        motion += (roll - lip_roll(velocity_along.w, birth, last, discharge.w, across_fraction.xz)) * free;
    }
    var receiving_motion = 0.0;
    var receiving_level = edge_receiver.y;
    // Along the path the release time runs backwards. Convert its
    // derivative with the local speed, including the end tapers.
    let taper = (fold_weight(station + 0.002) - fold_weight(station - 0.002)) * 250.0;
    let rise = slopes.x * taper / max(0.001, across_fraction.y);
    let slope = fold_weight(station) * vec2f(slopes.y,-slopes.z / max(0.1, length(velocity_along.xyz))) + vec2f(0.0,rise);
    if edge_receiver.z > 0.5 && across_fraction.w > 0.63 {
        // Follow the same interaction height as the receiving surface. Only
        // the optical contact moves; source locations stay on the fall record.
        let contact = select(0.0, smoothstep(0.63, 1.0, across_fraction.w), edge_receiver.z > 1.5);
        let height = clamp(wake_at(position.xz, 0.0).x, -0.42, 0.42);
        let previous = clamp(wake_at(position.xz, -fall_frame.clock.y).x, -0.42, 0.42);
        position.y += contact * height;
        receiving_level += height;
        receiving_motion = contact * (height - previous);
    }
    let world = vec4(position, world_time.w);
    return SheetVertex(view.view_proj * vec4(world.xyz, 1.0), world, velocity_along,
        vec4f(discharge.xy, max(discharge.z, 0.0), discharge.w), across_fraction, edge_receiver.x, vec3(receiving_motion, position.y - receiving_level, edge_receiver.z),
        slope, motion, edge_receiver.w);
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

fn splash_shade(input: SheetVertex, footprint: vec2f) -> FallOutput {
    let phase = input.across_fraction.w;
    let corner = input.across_fraction.xz;
    let q = corner + input.discharge.xx * 29.0;
    let airborne = input.across_fraction.y < -1.5;
    let mist = !airborne && abs(input.discharge.w - 1.0) < 0.5;
    let turning = !airborne && input.discharge.w > 1.5;
    let age = smoothstep(0.0, 0.09, phase) * (1.0 - smoothstep(0.53, 1.0, phase));
    let foam_gain = 0.80 + 0.20 * smoothstep(0.04, 0.50, input.detail.x + input.detail.y);
    let extent = dot(corner,corner);
    if extent > 1.0 { discard; }
    let rolling = foam_noise(q * vec2f(4.5,2.9) + phase * vec2f(0.53,1.52));
    let wide = 1.0 - smoothstep(0.015, 0.58 + 0.42 * rolling, extent);
    var alpha = input.discharge.z * wide;
    var shade = 0.78 + 0.32 * rolling;
    if mist {
        alpha *= age * (0.018 + 0.041 * rolling) * receiving_fade(input,0.17);
    } else {
        let detail = foam_noise(q * vec2f(16.3,9.3) + rolling * 1.73);
        let cloud = 0.53 * rolling + 0.47 * detail;
        if airborne {
            // The larger parcels split into smaller moving groups.
            // Filter subpixel grains towards their mean coverage.
            let scale = clamp(input.detail * vec2f(89.0,39.0),vec2f(1.7),vec2f(7.7));
            let jitter = vec2f(rolling - 0.5,detail - 0.5);
            let d = corner + jitter * vec2f(0.54,0.36);
            let tint = foam_noise(q * scale + 1.7 * jitter);
            let lobe = smoothstep(0.15,0.72,0.34 + 0.65 * tint + 0.46 * rolling - dot(d,d));
            let strand = smoothstep(0.0,0.4,(0.53 - abs(d.x)) + 0.37 * (detail - 0.5));
            let aa = max(footprint.x * scale.x,footprint.y * scale.y);
            let fine = mix(smoothstep(0.38,0.85,detail + (tint - 0.5) * 0.42),0.37,smoothstep(1.1,3.8,aa));
            let down = mix(strand,lobe,0.29 + 0.48 * input.discharge.x);
            let wet = 0.076 + 0.24 * tint + fine * 0.72 + 0.29 * smoothstep(0.4,0.81,rolling);
            let grain = mix(wet * down, 0.23 * cloud, input.discharge.w);
            alpha = min(1.0,alpha * grain) * receiving_fade(input,0.028);
            shade = 0.18 + 0.46 * rolling + 0.33 * input.discharge.x + 0.22 * fine;
        } else {
            var beads = smoothstep(0.51,0.78,cloud);
            if turning {
                let fleck = foam_noise(q * vec2f(45.1,26.8) + detail * 2.26);
                let lace = smoothstep(0.43,0.77,0.67 * cloud + 0.33 * fleck);
                beads = (0.026 + 0.87 * lace) * (0.41 + 0.72 * fleck);
                shade *= 0.82 + 0.48 * fleck;
            }
            alpha *= age * foam_gain * beads * receiving_fade(input,0.059);
        }
    }
    if alpha < 0.008 { discard; }
    let up = vec3(0.0, 1.0, 0.0);
    let point = input.world_time.xyz;
    let direct = fall_beam(point) * max(0.0, environment_sun_direction().y);
    if mist {
        let mu = dot(normalize(point - view.camera_xyz_time.xyz),environment_sun_direction());
        shade *= 0.65 + 0.35 * (0.64 / pow(1.36 - 1.2 * mu,1.5));
    }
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
fn curtain_shade(input: SheetVertex, solid: bool, look: vec3f, birth: f32, pixel: vec2f, packet: f32) -> FallOutput {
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
    let outward = vec3f(-across.z,0.0,across.x);
    let normal = normalize(cross(across + input.detail.x * outward,tangent + input.detail.y * outward) + vec3f(0.0,0.0,1e-6));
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
    let base = select(-normal,normal,dot(normal,look) >= 0.0);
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
    let corner_width = fwidth(input.across_fraction.xz);
    let folded = cross(dpdx(input.world_time.xyz), dpdy(input.world_time.xyz));
    if input.across_fraction.y < 0.0 {
        if solid { discard; }
        if input.across_fraction.y < -3.5 { return fan_shade(input, footprint, folded); }
        if input.across_fraction.y < -2.5 { return film_shade(input); }
        return splash_shade(input, corner_width);
    }
    let point = input.world_time.xyz;
    let look = normalize(view.camera_xyz_time.xyz - point);
    let birth = sheet_age(fall_frame.clock.x - input.world_time.w);
    return curtain_shade(input, solid, look, birth, footprint, fall_packet(lip, birth));
}

@fragment fn sheet_thin(input: SheetVertex) -> FallOutput {
    return sheet_shade(input, false);
}
@fragment fn sheet_solid(input: SheetVertex) -> FallOutput {
    return sheet_shade(input, true);
}
