// The glass moves with the camera. A sample is (depth relative to the
// displaced sheet, seconds since immersion or emergence). The dry camera
// never needs a readback. A bit in each page says whether it has water.
struct Port {
    dimensions: vec2u,
    side: u32,
    continuity: u32,
    clock: vec4f,
    phase: vec2f,
    flags: array<atomic<u32>,2>,
    points: array<vec2f>,
}
@group(1) @binding(2) var live_scene: texture_2d<f32>;
@group(2) @binding(0) var<storage, read_write> port: Port;
@group(2) @binding(1) var<storage, read> cut: vec4u;
@group(2) @binding(2) var lens_depth: texture_2d_array<f32>;
@group(2) @binding(3) var optical_image: texture_storage_2d<rgba16float, write>;
@group(2) @binding(4) var filtered_image: texture_2d<f32>;
@group(2) @binding(5) var linear_filter: sampler;

const CAPILLARY = 0.00272; // sqrt(surface tension / (density * gravity))
const ENTER = 0.10;
const WET = 1u;
const VISIBLE = 2u;

fn spot(index:vec2u, size:vec2u, side:u32) -> u32 {
    return index.x + (index.y + side * size.y) * size.x;
}

@compute @workgroup_size(8,8)
fn wet_glass(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(optical_image) / 4u;
    if any(id.xy >= size) { return; }
    let old = 1u - port.side;
    let valid = port.continuity > 1u && atomicLoad(&port.flags[old]) != 0u;
    if cut.y == 0u && !valid { return; }

    let uv = (vec2f(id.xy) + 0.5) / vec2f(size);
    var depth = -0.02;
    if cut.y != 0u {
        let pixel = vec2i(uv * vec2f(port.dimensions));
        depth = textureLoad(lens_depth,pixel,i32(port.side),0).x;
    }
    let immersed = depth > 0.;
    let dt = port.clock.x;
    var before = vec2(-0.02,DRAIN);
    if valid { before = port.points[spot(id.xy,size,old)]; }
    var age = min(DRAIN, before.y + dt);
    if (before.x > 0.) != immersed && port.continuity != 0u {
        // Interpolate the instant this part of the window met the wave.
        age = dt * abs(depth) / max(0.000001,abs(depth - before.x));
    }
    port.points[spot(id.xy,size,port.side)] = vec2(depth,age);
    var mask = select(0u,WET,immersed);
    if age < select(DRAIN,ENTER,immersed) || abs(depth) < 2. * CAPILLARY { mask |= VISIBLE; }
    if mask != 0u { atomicOr(&port.flags[port.side],mask); }
}

fn water_patch(p: vec2i, size:vec2u) -> vec2f {
    let at = vec2u(clamp(p,vec2i(0),vec2i(size) - 1));
    return port.points[spot(at,size,port.side)];
}

// A cap with a rounded shoulder. Its slope bends rays towards the axis.
// Drainage advances in the projected direction of gravity on the glass.
fn bead(point:vec2f, fall:vec2f, radius:f32, age:f32) -> vec3f {
    let p = (point - fall) / radius;
    let cell = floor(p);
    let r = fract(vec3(cell.xyx) * vec3(0.103,0.118,0.137));
    let h = r + dot(r,r.yzx + 33.33);
    let random = fract((h.xxy + h.yzz)*h.zyx);
    var delta = fract(p) - 0.5 - (random.xy - 0.5)*0.47;
    // Small beads pin to the port. Larger ones elongate and slip.
    let axis = fall*inverseSqrt(1.e-6+dot(fall,fall));
    delta -= 0.19*dot(delta,axis)*axis*random.y;
    delta *= 1. + 0.16*sin(22.*delta.yx + random.yz);
    let extent = (0.08+0.11*random.z)*(1.-smoothstep(0.23,DRAIN,age));
    let d = delta / max(0.001,extent);
    let f = max(0.,1. - dot(d,d));
    let strength = smoothstep(0.,0.60,f)*smoothstep(0.41,0.89,random.z);
    return vec3(-0.098 * d * sqrt(f),strength);
}

fn thickness(cell:vec2f) -> f32 {
    var p = fract(cell.xyx * vec3(0.103,0.118,0.137));
    p += dot(p,p.yzx+33.33);
    return fract((p.x+p.y)*p.z);
}

// Analytic slope of a smoothly interpolated thickness field. Rotate the
// smaller scale so the two populations do not share the same axes.
fn film_slope(place: vec2f) -> vec2f {
    let c = floor(place);
    let r = fract(place);
    let lo = thickness(c);
    let hi = thickness(c+vec2f(1.));
    let adj = vec2(thickness(c+vec2f(1.,0.)),thickness(c+vec2f(0.,1.)));
    let curve = r*r*(3.-2.*r);
    return 6.*r*(1.-r)*mix(adj-lo,hi-adj.yx,curve.yx);
}

fn at_scene(uv:vec2f) -> vec3f {
    let px = clamp(vec2i(uv * vec2f(port.dimensions)),vec2i(0),vec2i(port.dimensions)-1);
    return textureLoad(live_scene,px,0).rgb;
}

@compute @workgroup_size(8,8)
fn refract_glass(@builtin(global_invocation_id) id: vec3u) {
    if (atomicLoad(&port.flags[port.side]) & VISIBLE) == 0u { return; }
    let size = textureDimensions(optical_image);
    let uv = (vec2f(id.xy)+0.5)/vec2f(size);
    let grid = uv * vec2f(size / 4u) - 0.5;
    let p = vec2i(floor(grid));
    let f = fract(grid);
    let a = water_patch(p,size/4u);
    let b = water_patch(p+vec2i(1,0),size/4u);
    let c = water_patch(p+vec2i(0,1),size/4u);
    let d = water_patch(p+vec2i(1),size/4u);
    let contact = mix(mix(a,b,f.x), mix(c,d,f.x), f.y);
    let age = contact.y;
    let submerged = contact.x > 0.;
    let edge = 1.-smoothstep(0.,2.*CAPILLARY,abs(contact.x));
    let level = dot(uv-0.5,port.clock.zw);
    let sweep = 0.153 + 0.118*level;
    let wash = 1. - smoothstep(0.013,select(sweep,ENTER,submerged),age);
    let drain = select(1. - smoothstep(0.16,DRAIN,age), 0., submerged);
    if wash + edge + drain <= 0. {
        textureStore(optical_image,vec2i(id.xy),vec4f(0.));
        return;
    }
    let aspect = vec2(port.clock.y,1.);
    let grad = vec2(mix(b.x-a.x,d.x-c.x,f.y),mix(c.x-a.x,d.x-b.x,f.x))/aspect;
    let rim = grad * inverseSqrt(dot(grad,grad)+1.e-8);
    let g = port.clock.zw;
    let fall = (age-0.09*(1.-exp(-age/0.09)))*g;
    let angle = port.phase.x - age*port.phase.y;
    let offset = 0.24 * vec2(sin(3.*angle),cos(4.*angle));
    let point = (uv - 0.5)*aspect + offset;
    let pool = point - 1.14*fall;
    let rotation = mat2x2f(vec2(0.80,0.60),vec2(-0.60,0.80));
    let broad = film_slope(4.8*rotation*pool + 3.47);
    let fine = film_slope(12.*(point - 1.78*fall) + 2.13);
    // Air-to-water angular change across the two slopes. The glass is
    // fixed and only the outer surface has curvature.
    let bend = (1.333-1.) * (0.079 * transpose(rotation)*broad + 0.036*fine);
    var cap = vec3f(0.);
    if drain > 0. {
        let tilt = mat2x2f(vec2(0.96,0.28),vec2(-0.28,0.96));
        let small = bead(rotation*point+0.41,rotation*fall*0.24,0.105,age);
        let large = bead(transpose(tilt)*point-0.33,transpose(tilt)*fall*0.65,0.185,age);
        cap = select(vec3(transpose(rotation)*small.xy,small.z),vec3(tilt*large.xy,large.z),large.z > small.z);
    }
    let drop = cap.z * drain * (1.-wash);
    // Retain a small unscattered contribution. A source narrower than
    // a sample of the defocused image keeps its exact screen position.
    let opacity = clamp(wash + edge + 0.77*drop,0.,0.952);
    if opacity < 0.002 {
        textureStore(optical_image,vec2i(id.xy),vec4f(0.));
        return;
    }
    let distortion = bend * wash + cap.xy * drop;
    let displaced = uv + (distortion + 0.042 * edge * rim) / aspect;
    let blur = (0.0065 + 0.004*wash + 0.005*edge)/aspect;
    let column = vec2(0.39,0.91)*blur;
    let row = vec2(0.91,-0.39)*blur;
    // Average over a defocused aperture, limiting the contribution of
    // an isolated bright spark to avoid replicating it at each tap.
    let k = at_scene(displaced);
    let x = at_scene(displaced+column);
    let y = at_scene(displaced-column);
    let z = at_scene(displaced+row);
    let w = at_scene(displaced-row);
    // Only radiance supported across a diameter of the aperture can
    // fill its blurred image. A single tap on the Sun otherwise draws
    // another full-strength Sun at the location of that tap.
    let limit = 5.*max(min(x,y),min(z,w));
    let lens = (min(k,limit)+min(x,limit)+min(y,limit)+min(z,limit)+min(w,limit))*0.2;
    textureStore(optical_image,vec2i(id.xy),vec4(lens*opacity,opacity));
}

struct GlassVertex {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}
@vertex fn glass_vertex(@builtin(vertex_index) i:u32,@location(0) flags:u32) -> GlassVertex {
    let p = vec2f(vec2u(i & 1u,i >> 1u))*2.;
    if (flags & VISIBLE) == 0u { return GlassVertex(vec4(0.,0.,0.,1.),vec2f(0.)); }
    return GlassVertex(vec4(p*2.-1.,0.,1.),vec2(p.x,1.-p.y));
}
struct GlassOut {
    @location(0) colour: vec4f,
    @location(1) motion: vec2f,
    @location(2) reactive: f32,
}
@fragment fn glass_fragment(input:GlassVertex) -> GlassOut {
    let colour = textureSample(filtered_image,linear_filter,input.uv);
    if colour.a == 0. { discard; }
    return GlassOut(colour,vec2f(0.),min(1.,colour.a*2.));
}
