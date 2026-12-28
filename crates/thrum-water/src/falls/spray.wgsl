// Linear drag in the air sheltered by the sheet. Use this same
// trajectory for the motion vector, including vertical drag and wind.
struct SprayTravel {
    offset: vec3f,
    velocity: vec3f,
    previous: vec3f,
}

fn spray_travel(t: f32, launch: vec3f, drag: f32) -> SprayTravel {
    let terminal = fall_frame.wind.xyz * 0.32 - vec3f(0.0,9.81 / drag,0.0);
    let delta = launch - terminal;
    let decay = exp(-t * drag);
    let previous_t = max(0.0,t - fall_frame.clock.y);
    return SprayTravel(terminal * t + delta * ((1.0 - decay) / drag),
        terminal + delta * decay,
        terminal * previous_t + delta * ((1.0 - exp(-previous_t * drag)) / drag));
}

fn spray_corner(ix: u32) -> vec2f {
    let index = array(0u,1u,2u,2u,1u,3u)[ix%6u];
    return 2.0 * vec2f(f32(index & 1u),f32(index >> 1u)) - 1.0;
}

fn spray_clock(interval: f32, phase: f32) -> vec2f {
    let cycles = round(FALL_LOOP / interval);
    let rate = cycles / FALL_LOOP;
    let clock = fall_frame.clock.x * rate + phase;
    return vec2f(fract(clock) / rate,floor(clock) - floor(clock / cycles) * cycles);
}

// The contact stores the tangential velocity left on the rock and
// the lost normal speed. Each burst leaves in that local frame.
fn rock_spray(ix: u32, source: vec4f, film: vec4f, flow: vec4f, normal: vec3f, ages: vec2f) -> SheetVertex {
    var gone: SheetVertex;
    gone.clip = vec4f(0.0,0.0,-1.0,1.0);
    let speed = flow.w;
    let wet = smoothstep(0.50,3.8,speed) * sqrt(1.0 - exp(-64.0 * flow.y));
    if wet < 0.008 { return gone; }
    let lane = f32(ix / 6u);
    let seed = vec2f(film.w * 23.71,lane);
    let mist = lane < 3.0;
    let crown = !mist && lane < 10.0;
    let size = noise_hash(seed + 7.0);
    let interval = select(mix(0.41,0.82,size),mix(0.88,1.34,size),mist);
    let clock = spray_clock(interval,noise_hash(seed + 3.0));
    let t = clock.x;
    if t < ages.x || t >= ages.y { return gone; }
    let grain = noise_hash(seed + vec2f(17.0,clock.y));
    let kick = noise_hash(seed + vec2f(clock.y,32.0));
    let wave = fall_packet(film.w,sheet_age(fall_frame.clock.x - source.w - t));
    let pulse = sqrt(clamp(1.0 + 1.87 * wave,0.42,1.63));
    let across = normalize(cross(normal,film.xyz) + vec3f(0.0001,0.0,0.0001));
    let forward = cross(across,normal);
    let fan = (grain - 0.5) * across + (kick - 0.37) * forward;
    let lift = mix(0.16,select(0.58,0.36,crown),size);
    let initial = 0.40 * film.xyz + speed * pulse * (lift * normal + fan * select(0.83,0.39,crown));
    let launch = initial * min(1.0,length(film.xyz - speed * normal) / max(0.001,length(initial)));
    let travel = spray_travel(t,launch,select(0.78,6.1,mist));
    let rise = dot(travel.offset,normal);
    if rise <= 0.0 { return gone; }
    let phase = clamp(t / min(interval,max(0.05,2.0 * dot(launch,normal) / max(0.1,9.81 * normal.y))),0.0,1.0);
    let centre = source.xyz + 0.012 * normal + travel.offset;
    let eye = normalize(view.camera_xyz_time.xyz - centre);
    let side = normalize(cross(eye,travel.velocity) + vec3f(1e-6,0.0,0.0));
    let corner = spray_corner(ix);
    let rim = select(mix(0.007,0.021,grain),mix(0.054,0.13,grain) * (0.57 + 0.76 * phase),crown);
    let radius = select(rim,0.19 * (0.61 + phase),mist) * mix(0.25,1.0,wet) * pulse;
    let spread = radius + select(0.004 * length(travel.velocity),0.0,mist || crown);
    let point = centre + radius * corner.x * side + spread * corner.y * cross(side,eye);
    let density = wet * smoothstep(0.0,0.025,rise);
    return SheetVertex(view.view_proj * vec4f(point,1.0),vec4f(point,phase),film,
        vec4f(grain,kick,density,select(select(0.0,2.0,crown),1.0,mist)),
        vec4f(corner.x,-1.0,corner.y,phase),vec3f(0.0),vec3f(0.0),vec2f(0.0),travel.offset-travel.previous,0.0);
}

fn pool_shift(height: f32, incoming: vec3f, flight: f32) -> vec3f {
    let delay = landing_delay(height, -incoming.y, flight);
    return vec3f(incoming.x * delay, height, incoming.z * delay);
}

// A strip carries downwards momentum rho q v per metre of lip.
// Equate that to rho g h^2 for the scale of the returning boil.
// A few sites carry a lobe of many drops, the rest its satellite drops.
fn pool_vertex(ix: u32, origin: vec4f, incident: vec4f, site: vec4f, span: vec3f, ages: vec2f) -> SheetVertex {
    var gone: SheetVertex;
    gone.clip = vec4f(0.0,0.0,-1.0,1.0);
    let primary = ix < 6u;
    let mist = primary && site.z < FALL_CONTACT_DROPS;
    let crown = primary && !mist && site.z < 4.0 * FALL_CONTACT_DROPS;
    let speed = max(0.0,-incident.y);
    let depth = site.w;
    let flux = depth * length(incident.xyz);
    let head = min(1.0,sqrt(flux * speed / 9.81));
    let wet = smoothstep(0.5,4.2,speed) * (1.0 - exp(-90.0 * depth));
    if wet < 0.008 { return gone; }
    let seed = vec2f(site.x * 0.187,site.z + 7.18);
    let sibling = f32(ix / 6u);
    let offset = noise_hash(seed + 11.719);
    let interval = select(mix(0.62,0.91,offset),mix(0.94,1.24,offset),mist);
    let clock = spray_clock(interval,noise_hash(seed) - sibling * 0.024);
    let t = clock.x;
    if t < ages.x || t >= ages.y { return gone; }
    let cycle = clock.y;
    let id = seed + vec2f(cycle * 0.71,cycle * 1.21);
    let spray = id + sibling * 34.18;
    let turn = mix(noise_hash(id + 19.63),noise_hash(spray + 19.63),0.38);
    let kick = mix(noise_hash(id + 11.91),noise_hash(spray + 11.91),0.54);
    let grain = noise_hash(spray + 22.12);
    let birth = sheet_age(fall_frame.clock.x - origin.w - t);
    let wave = fall_wave(incident.w,birth);
    let pulse = sqrt(clamp(1.0 + 1.84 * wave.x,0.28,1.72));
    // Rocks can turn the water far from the original lip normal.
    // Resolve the splash in the frame of the arriving jet.
    let tangent = vec3f(incident.x,0.0,incident.z);
    let face = vec3f(-span.z,0.0,span.x);
    let fallback = select(-face, face, dot(tangent,face) >= 0.0);
    let outward = normalize(tangent + 0.0001 * fallback);
    let edge = vec3f(outward.z,0.0,-outward.x);
    let across = (turn - 0.5) - 0.19 * clamp(wave.y,-1.0,1.0);
    let up = vec3f(0.0,1.0,0.0);
    let rim = min(0.53 * speed,sqrt(9.81 * head)) * pulse;
    let lift = select(speed * mix(0.19,0.55,kick) * pulse, rim * mix(0.66,1.38,kick),crown);
    let elevation = select(lift,rim * (1.4 + 0.71 * kick),mist);
    let drift = (outward * mix(0.21,0.94,grain) + edge * across * 1.09) * rim;
    let initial = up * elevation + 0.16 * tangent + drift * select(1.16,0.73,crown);
    let launch = initial * min(1.0,length(incident.xyz) / max(0.001,length(initial)));
    // Closed form flight in the local air. The smallest suspended
    // drops exchange momentum with it much sooner than the large ones.
    let drag = select(mix(1.20,0.52,offset),select(0.56,6.1,mist),crown || mist);
    let path = spray_travel(t,launch,drag);
    let displacement = path.offset;
    let velocity = path.velocity;
    if displacement.y <= 0.0 { return gone; }
    let phase = clamp(t / max(0.08,min(interval,2.0 * launch.y / 9.81)),0.0,1.0);
    let previous = path.previous;
    let pool = pool_shift(clamp(wake_at(origin.xz,0.0).x,-0.42,0.42),incident.xyz,span.y);
    let last = pool_shift(clamp(wake_at(origin.xz,-fall_frame.clock.y).x,-0.42,0.42),incident.xyz,span.y);
    let centre = origin.xyz + displacement + pool;
    let eye = normalize(view.camera_xyz_time.xyz - centre);
    let vertical = vec3f(view.view_proj[0].y,view.view_proj[1].y,view.view_proj[2].y);
    let direction = select(velocity,vertical,crown || mist);
    let side = normalize(cross(eye,direction) + vec3f(1e-6,0.0,0.0));
    let axis = cross(side,eye);
    let corner = spray_corner(ix);
    let boil = head * (0.57 + 0.34 * grain) * (0.47 + 0.88 * phase);
    let cloud = head * (0.93 + 1.68 * phase);
    let radius = select(mix(0.005,0.014,grain * grain),select(boil,cloud,mist) * pulse,crown || mist);
    let stretch = select(0.004 * length(velocity),0.0,crown || mist);
    var local = displacement + radius * corner.x * side + (radius + stretch) * corner.y * axis;
    var travel = displacement - previous;
    if crown {
        // A pressure burst is connected to its foot while it rises.
        // The slow tail and the fast leading edge spread along the throw.
        let tail = 0.23 * phase;
        let foot = tail * displacement - 0.15 * head * up;
        let tip = displacement + normalize(launch) * (0.76 * radius);
        // The lobe has thickness even looking along the throw. Project a
        // round cross section stretched along its half-chord. For a chord
        // projection p, the square root of r²I + p pᵀ is
        // rI + p pᵀ / (r + sqrt(r² + pᵀp)). No axis flips at the apex.
        let chord = 0.5 * (tip - foot);
        let projected = chord - dot(chord,eye) * eye;
        let width = 0.77 * radius;
        let along = sqrt(width * width + dot(projected,projected));
        let plane = corner.x * side + corner.y * axis;
        let reach = dot(projected,plane) / (width + along);
        local = 0.5 * (foot + tip) + width * plane + reach * chord;
        travel *= mix(tail,1.0,0.5 + 0.5 * reach);
    }
    let point = origin.xyz + pool + local;
    let motion = travel + (pool - last);
    let spread = site.y / max(0.03,head);
    // The projected area of a drifting cloud grows with radius squared.
    // The energy that produced the finest spray scales with speed squared.
    let dilution = head / max(0.018,cloud);
    let haze = 0.32 * speed * speed * spread * dilution * dilution;
    let optical = select(select(1.0,2.95 * speed * spread,crown),haze,mist);
    let opacity = wet * min(2.4,optical * pulse) * smoothstep(0.0,0.035,displacement.y);
    return SheetVertex(view.view_proj * vec4f(point,1.0), vec4f(point,phase), incident,
        vec4f(grain,kick,opacity,select(select(0.0,2.0,crown),1.0,mist)),
        vec4f(corner.x,-0.5,corner.y,phase),vec3f(0.0),vec3f(0.0),fall_foam(origin.xz),motion,0.0);
}
