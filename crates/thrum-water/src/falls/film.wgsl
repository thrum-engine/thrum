// Each instance bounds a piece of the film on the visible rock. The
// underlying point comes from actual scene depth, even on a convex edge.
// No straight chord between two contacts is visible through the air.
fn film_vertex(ix: u32, source: vec4f, initial: vec4f, flow: vec4f, normal: vec3f) -> SheetVertex {
    if ix >= 6u {
        let slot = f32(ix / 6u - 1u);
        let seed = select(slot + FALL_CONTACT_DROPS, slot, slot < 3.0);
        let corner = array(0u,1u,2u,2u,1u,3u)[ix%6u];
        let incident = initial.xyz - flow.w * normal;
        let sideways = normalize(cross(normal,initial.xyz) + vec3f(0.0001,0.0,0.0001));
        return splash_vertex(source,vec4f(incident,initial.w),vec4f(0.0,0.0,seed,flow.y),
            vec4f(sideways.x,-1.25,sideways.z,f32(corner)),vec4f(normal,1.0));
    }
    let v = normalize(view.camera_xyz_time.xyz - source.xyz);
    let helper = select(vec3f(0.0,1.0,0.0), vec3f(1.0,0.0,0.0), abs(v.y)>0.98);
    let x = normalize(cross(v, helper));
    let y = cross(x, v);
    let index = array(0u,1u,2u,2u,1u,3u)[ix];
    let corner = vec2f(f32(index & 1u),f32(index >> 1u)) * 2.0 - 1.0;
    let p = source.xyz + (x * corner.x + y * corner.y) * flow.x;
    return SheetVertex(view.view_proj * vec4f(p, 1.0), vec4f(p,source.w), initial, flow,
        vec4f(corner.x,-3.0,corner.y,0.0), 0.0, normal, vec2f(0.0), source.xyz, 1.0);
}

fn film_shade(input: SheetVertex) -> FallOutput {
    let point = film_ground(input);
    let centre = input.motion;
    let delta = point - centre;
    let radius = input.discharge.x;
    if dot(delta, delta) >= radius * radius { discard; }
    let normal = normalize(input.receiving);
    let velocity = input.velocity_along.xyz;
    let speed = max(length(velocity), 0.1);
    let helper = select(vec3f(0.0,1.0,0.0), vec3f(1.0,0.0,0.0), abs(normal.y)>0.98);
    let across = normalize(cross(normal, velocity) + cross(normal, helper) * 0.001);
    let along = cross(across, normal);
    let offset = vec2f(dot(delta,across), dot(delta,along));
    let u = input.velocity_along.w + offset.x;
    let birth = sheet_age(fall_frame.clock.x - input.world_time.w - offset.y/speed);
    let phase = vec2f(u, birth);
    let pulse = sheet_noise(phase, FALL_LOOP, vec2f(5.2,12.4), vec2f(3.2,11.9)) - 0.5;
    let roll = sheet_noise(phase + vec2f(0.032,0.009)*pulse, FALL_LOOP, vec2f(23.6,46.2),vec2f(41.8, 24.7)) - 0.5;
    let grain = sheet_noise(phase, FALL_LOOP, vec2f(64.1,129.8), vec2f(7.5,15.7)) - 0.5;
    let hit = smoothstep(0.35, 3.1, input.discharge.w);
    let span = mix(min(radius,0.125), radius * 0.79, hit);
    let width = offset / vec2f(radius,span);
    let distance = dot(width,width);
    let boundary = 0.74 + 0.38 * pulse + 0.34 * roll + 0.22 * grain;
    let contact = 1.0 - smoothstep(0.004, 0.038 + 0.12 * radius, abs(dot(delta,normal)));
    let weight = contact * (1.0-smoothstep(0.01,boundary,distance));
    if weight < 0.02 { discard; }

    // Even a thin, clear film reflects the sky. Use the local load
    // to roll the surface, and reserve white scatter for deeper water.
    let load = fall_packet(u,birth);
    let depth = min(0.12,input.discharge.y * clamp(1.0 + 1.77 * load + 0.61 * pulse,0.27,1.95));
    let wet = 1.0 - exp(-4800.0 * depth);
    let churn = smoothstep(0.4,4.0,input.discharge.z);
    let filling = 1.0 - exp(-120.0 * depth);
    let bubbles = smoothstep(0.07,0.91,0.33 * churn + 0.15 * hit + 0.81 * pulse + 0.62 * roll + 0.82 * grain) * filling;
    let scattering = 1.0 - exp(-filling * (0.09 + 1.35 * bubbles));
    let eye = normalize(view.camera_xyz_time.xyz - point);
    let face = normalize(normal + (0.48 + 0.61 * filling) * (across * (0.43 * roll + 0.37 * grain)
        + along * (0.62 * load + 0.4 * pulse + 0.3 * roll - 0.28 * grain)));
    let nv = clamp(dot(face,eye),0.0,1.0);
    let fresnel = water_fresnel(nv) * (1.0 - 0.81 * bubbles);
    let reflected = environment_reflection(reflect(-eye, face),0.085 + 0.35 * bubbles,nv).radiance;
    let light = environment_sun_direction();
    let direct = fall_beam(point);
    let sky = environment_diffuse(face);
    let diffuse = (sky + direct * max(0.0,dot(face, light))) / 3.14159265;
    let colour = mix(vec3(0.018,0.082,0.096),vec3(0.79,0.88,0.91),bubbles);
    let bulk = (1.0 - fresnel) * scattering;
    let extinction = bulk + fresnel + 0.16 * (1.0 - fresnel - bulk);
    let alpha = weight * extinction * 0.87 * wet;
    if alpha < 0.006 { discard; }
    let glint = pow(max(dot(reflect(-light,face),eye),0.0),235.0) * (0.37 - 0.31 * bubbles);
    let radiance = (reflected * fresnel + glint * direct + bulk * diffuse * colour) / extinction;
    let fog = environment_aerial(point,input.clip.xy * view_aux.viewport_inv_viewport.zw);
    let result = (radiance * fog.transmission + fog.scatter) * environment_storage_scale();
    return FallOutput(vec4f(result,alpha),fall_motion(point,velocity*fall_frame.clock.y),alpha);
}
