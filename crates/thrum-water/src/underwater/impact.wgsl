// The interface and the opaque scene already own depth. Present gas on
// just the wet side of the submitted lens. One instance per live strike,
// irrespective of how many simulation steps led to this presentation.
struct AirPlume {
    @location(0) centre: vec4f, // moving x, level + rise, z, gas m³
    @location(1) radii: vec4f,  // along half-width, depth, across half-width, age
    @location(2) drift: vec4f,  // bearing, phase, times since pinch in sqrt(r/g)
    @location(3) shape: vec4f,  // radius, level, distance risen, opening
    @location(4) trail: vec4f,  // lateral travel, time to pinch, maximum depth
}

struct AirVertex {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) profile: vec3f,
    @location(2) load: vec3f, // coverage or optical thickness, level, kind
}

fn air_corner(id: u32) -> vec2f {
    return array(vec2f(0.,0.),vec2f(1.,0.),vec2f(0.,1.),
                 vec2f(0.,1.),vec2f(1.,0.),vec2f(1.,1.))[id%6u];
}

fn air_seed(i:f32, phase:f32) -> vec4f {
    var p = fract(vec4f(i,i+1.,phase,phase+i) * vec4f(0.1031,0.1223,113.97,0.1089));
    p += dot(p,p.wzxy+19.15);
    return fract((p.wyxz+p.xwzy)*p.zxyw);
}

// The radius goes continuously to zero at the neck. Use a smooth
// confined constriction while it is still open. After separation
// a free cap rounds off at the detached tip.
fn pocket_shape(u:f32, below:bool, time:f32) -> vec2f {
    let side = select(1.-u,u,below);
    let roll = smoothstep(0.,1.32,time);
    let t = select(0.47*u*(1.-roll), 0.47+0.53*u+sqrt(roll)*(0.27-0.34*u),below);
    let pinch = smoothstep(-1.35,0.,time);
    let open = 1.-pinch*exp(-3.2*side*side);
    let neck = mix(1.30,0.78,t)*sqrt(max(0.,open));
    let bulb = 2.*sqrt(max(0.,u*(1.-u)));
    let cap = smoothstep(0.,0.47,time);
    let upper = neck*(1.-roll);
    let lower = mix(neck,bulb,cap)*(1.-0.53*roll);
    return vec2f(select(upper,lower,below),t);
}

// Two continuous lips meet at the pressure minimum. Until separation
// the lower one is pulled along the body's path, after it the upper lip
// recoils to the surface and the lower one rolls into the detached gas.
fn pocket_wall(p:AirPlume, id:u32, empty:AirVertex) -> AirVertex {
    let r = p.shape.w;
    let extent = p.radii.y;
    let time = p.drift.w;
    let support = smoothstep(1.75,3.45,extent/p.shape.x);
    if r<=0. || time>=1.55 || support<=0. {return empty;}
    let corner = air_corner(id);
    let wedge = id/6u;
    let phi = 6.2831853 * ((f32(wedge%20u)+corner.x)/20. + p.drift.z);
    let row = wedge/20u;
    let below = row>=12u;
    let u = (f32(row%12u)+corner.y)/12.;
    let wall = pocket_shape(u,below,time);
    let t = wall.y;
    let left = pocket_shape(max(0.,u-0.014),below,time);
    let right = pocket_shape(min(1.,u+0.014),below,time);
    let slope = r*(right.x-left.x) / max(0.00001,extent*(right.y-left.y));
    let phase = phi+3.*t-1.6*time;
    let ripple = 0.026*sin(3.*phase)+0.022*sin(7.*phi-14.*t+time)
        + 0.025*sin(2.*phi+22.*t-6.*time);
    let radial = vec2f(cos(phi),sin(phi));
    let xz = p.centre.xz + t*p.trail.xy + r*radial*wall.x*(1.+ripple);
    let world = vec3f(xz.x,p.centre.y-extent*t,xz.y);
    let strength = support * (1.-smoothstep(0.12,1.55,time));
    return AirVertex(view.view_proj*vec4f(world,1.),world,
                     normalize(vec3f(radial.x,slope+0.12*sin(2.*phi+22.*t-6.*time),radial.y)),vec3f(strength,p.shape.y,-2.0+time));
}

// A cluster starts in the annulus swept by the moving contact. Resolve
// the largest pockets, then put the balance of its charge into a dilute
// swarm. Variations in ascent stretch the swarm as it reaches the surface.
@vertex fn air_vertex(p: AirPlume, @builtin(vertex_index) id: u32) -> AirVertex {
    let empty = AirVertex(vec4f(0.,0.,-1.,1.),vec3f(0.),vec3f(0.),vec3f(0.));
    let quad = id/6u;
    if quad<480u {return pocket_wall(p,id,empty);}
    let slot = (quad-480u)%48u;
    let item = (quad-480u)/48u;
    let seed = air_seed(f32(slot),p.drift.z);
    let chord = air_seed(f32(quad)+19.,p.drift.z);
    let fine = item==0u;
    let a = p.radii.x;
    let b = p.radii.y;
    let c = p.radii.z;
    let r = p.shape.x;
    let cavity = p.shape.w;
    let t = p.drift.w;
    let radius_time = sqrt(r/9.81);
    let mixing = max(0.,t);
    let pressure = clamp(cavity/r,0.,1.);
    // Use independent strata along the track and around it. Ordering
    // both by angle would wrap the air in a visible screw thread.
    let station = 0.04+0.95*(f32(slot)+seed.x)/48.;
    let roll = 1.-exp(-0.74*mixing);
    let turn = 6.2831853 * (p.drift.z + 0.618034*f32(slot) + 0.17*seed.w)
        + 1.2*roll*(seed.z-0.5);
    let axis = vec2f(cos(turn),sin(turn));
    // The seal pulls the neck inwards. A shallow impact instead
    // diverts the cloud out around the obstructed part of the track.
    let reach = smoothstep(1.75,3.45,p.trail.w/r);
    let inward = 0.88*station*reach*pressure;
    let outward = pressure*(1.-reach)*station;
    let radial = (0.55+0.52*seed.z)*(1.-inward) + 0.39*outward
        + (0.06+0.38*seed.w+0.62*outward)*roll;
    let along = a*radial*axis.x;
    let across = c*radial*axis.y;
    let drift = p.trail.xy*station + p.drift.xy*along + vec2f(-p.drift.y,p.drift.x)*across;
    let spread = r*(0.37+0.29*roll+0.19*seed.y) + 0.12*p.shape.z;
    let swirl = 1.45*mixing*(0.45+seed.y);
    let sweep = 0.34*spread*vec2f(sin(swirl+turn),cos(0.65*swirl+turn));
    let local = (chord.xyz-0.5)*select(1.12*spread,0.,fine);
    // Partition the available air. Only a small fraction can survive as
    // large individual pockets. The rest contributes to bulk scattering.
    let volume = p.centre.w/48.;
    let nominal = min(0.0053,pow(0.2387324*volume*0.11/16.,1./3.));
    let rest = volume - 16.*4.1887902*nominal*nominal*nominal;
    let cw2 = chord.w * chord.w;
    let bead = nominal*pow(0.105+4.475*cw2*cw2,1./3.);
    let rt = max(bead,AIR_RADIUS);
    let slip = sqrt(9.81*rt+0.0000728/rt)/AIR_RISE;
    let rise = p.shape.z*(select(slip,1.,fine)+0.29*seed.y-1.10);
    let wobble = 6.2831853*chord.w + p.shape.z/(5.2*rt);
    let helical = select(1.12*bead,0.,fine)*vec2f(cos(wobble),sin(wobble));
    let xz = p.centre.xz+drift+sweep+local.xz+helical;
    let depth = b*station;
    let y = p.centre.y-depth + local.y + rise;
    let world = vec3f(xz.x,y,xz.y);
    let start = mix(-0.55,0.09,seed.x+0.24*seed.y);
    let fraction = mix(smoothstep(0.,0.35,p.radii.w/radius_time),
        0.07 + 0.93*smoothstep(start,start+0.72,t),pressure);
    let edge = p.shape.z/p.trail.w;
    let weight = fraction*(1.-smoothstep(0.76+0.16*seed.z,1.,edge));
    if y>p.shape.y+spread || weight<=0. {return empty;}
    let m = view.view_proj;
    var clip = m*vec4f(world,1.);
    if clip.w<=0.05 {return empty;}
    let focus = vec2f(length(vec3f(m[0].x,m[1].x,m[2].x)),
                      length(vec3f(m[0].y,m[1].y,m[2].y)));
    let corner = 2.*air_corner(id)-1.;
    if fine {
        // On plunging shores the lens already integrates the column.
        if LENS_PLUNGING && FOAM_ENABLED {return empty;}
        let tau = (AIR_OPACITY/AIR_COLUMN)*rest/(3.14159265*spread*spread);
        let dry = 1.-smoothstep(p.shape.y-spread,p.shape.y+spread,y);
        clip = vec4f(clip.xy+focus*spread*corner,clip.zw);
        return AirVertex(clip,world,vec3f(corner,seed.x),vec3f(weight*dry*tau,p.shape.y,1.));
    }
    // Wellek aspect ratio for deformable bubbles. Give the spheroid
    // the same volume, project its short axis onto the camera and tilt
    // with its path. From straight overhead it should still be round.
    let eo = 4.*bead*bead*9.81/0.0000728;
    let aspect = 1./(1.+0.163*pow(eo,0.757));
    let radius = bead*pow(aspect,-1./3.);
    let up = m[1].xy/focus;
    let dome = sqrt(max(0.,1.-(1.-aspect*aspect)*dot(up,up)));
    let size = radius*vec2f(1.,dome);
    let extent = max(size, vec2f(1.33*water.crest_now.hulls[0].w*clip.w/focus.y));
    let tilt = (1.-dome)*sin(wobble)*0.54;
    let axis_y = select(vec2f(0.,1.),normalize(up+tilt*vec2f(up.y,-up.x)),dot(up,up)>0.00001);
    let orientation = mat2x2f(vec2f(axis_y.y,-axis_y.x),axis_y);
    clip = vec4f(clip.xy+focus*(orientation*(extent*corner)),clip.zw);
    let dry = 1.-smoothstep(p.shape.y-radius,p.shape.y+radius,y);
    let amount = weight*dry*(size.x*size.y)/(extent.x*extent.y);
    let altitude = dot(orientation*corner,up);
    return AirVertex(clip,world,vec3f(corner,altitude),vec3f(amount,p.shape.y,2.));
}

@fragment fn air_fragment(in: AirVertex) -> Output {
    let pixel = vec2u(in.clip.xy);
    let eye = read_lens(pixel);
    let d = in.world - view.camera_xyz_time.xyz;
    let dist = max(length(d),0.00001);
    let ray = d/dist;
    let screen = in.profile.xy;
    let q = dot(screen,screen);
    let width = max(fwidth(q),0.0001);
    let footprint = fwidth(screen.y);
    if eye.signed_depth <= 0. || in.load.x <= 0. {discard;}
    let level = in.load.y;
    let depth = max(0.,level-in.world.y);
    var amount = in.load.x;
    var glow = 1.;
    var colour = vec3f(1.);
    if in.load.z < 0. {
        let a = 17.*in.world.xz + (in.world.y+0.18*in.load.z)*vec2f(11.,-7.);
        let rough = foam_grain(a);
        let fine = foam_grain(2.6*a-in.load.z);
        let n = normalize(in.profile + 0.13*rough.yzx + 0.11*fine.yzx);
        let cosine = -dot(n,ray);
        if cosine<=0. {discard;}
        let reflected = reflect(ray,n);
        let inner = refract(ray,n,1.333);
        let transmit = max(0.,-dot(inner,n));
        let fresnel = interface_fresnel(cosine,transmit);
        let sky = 0.21+1.23*smoothstep(-0.25,0.76,reflected.y);
        let rim = 1.-smoothstep(0.18,0.89,cosine);
        let forward = 0.24+0.74*smoothstep(-0.33,0.74,inner.y);
        let sun = max(0.,dot(reflected,environment_sun_direction()));
        glow = mix(forward,sky,fresnel) + 10.*pow(sun,230.);
        colour = mix(vec3f(0.45,0.77,0.65),vec3f(1.),smoothstep(0.08,0.92,glow));
        amount *= (0.28+0.66*max(rim,fresnel)) * smoothstep(0.,0.16,cosine);
    } else {
        if q>=1. {discard;}
        if in.load.z==1. {
            // A quartic projected kernel integrates to pi R²/3.
            let gas = 1.-q;
            // Unresolved bubbles travel with their cluster. Filter the grain
            // once its spacing is smaller than a pixel.
            let eddy = foam_noise(4.1*screen+13.*in.profile.zz);
            let grit = foam_noise(24.*screen+23.*in.profile.zz);
            let light = smoothstep(0.012,0.049,footprint);
            let dense = mix(0.35+2.35*grit*grit,1.,light);
            amount = bubble_return(3.*amount*gas*gas*(0.25+1.50*eddy)*dense);
        } else {
            let cosine = sqrt(1.-q);
            let ny = in.profile.z-cosine*ray.y;
            let reflected = ray.y+2.*cosine*ny;
            let bright = smoothstep(0.15,0.84,reflected);
            let rim = 1.-smoothstep(0.54,0.82,cosine);
            let shine = smoothstep(0.70,0.92,abs(reflected));
            glow = mix(0.75,0.055+1.7*bright,rim)+0.4*shine;
            amount *= (1.-smoothstep(1.-0.5*width,1.+0.5*width,q))*(0.21+0.78*rim);
        }
    }
    let incident = under_incident(vec3f(in.world.x,level,in.world.z)).total;
    let source = incident * colour * (glow/3.14159265) * exp(-optics.downwelling_mirror.xyz*depth);
    let result = water_path(source,incident,dist,eye.signed_depth,depth);
    return Output(vec4f(result*environment_storage_scale(),amount),vec2f(0.),amount);
}
