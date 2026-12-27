// A splash uses the same six quads per sector on still and moving water.
// Four follow a curved wall, two track water that has left the rim. The
// last three rows outlive the crown when a cavity returns a central jet.
fn impact_corner(vertex: u32) -> vec2f {
    let c = array(0u,1u,2u,2u,1u,3u)[vertex % 6u];
    return vec2f(f32(c & 1u),f32(c >> 1u));
}

fn impact_seed(lane: u32, quad: u32, key: f32) -> vec3f {
    let v=vec2f(f32(lane)+143.*key,f32(quad)+15.719);
    return vec3f(noise_hash(v),noise_hash(v+3.711),noise_hash(v+17.14));
}

// Share each sector's allowance between two drops. Vary their size
// without changing the volume. Larger splashes retain any surplus in film.
fn bead_radius(r: f32, fraction: f32, lane: u32, quad: u32, key: f32) -> f32 {
    let v = 0.06 + 0.88 * fract(0.618034*f32(lane)+31.417*key);
    let share = select(v,1.-v,quad == 1u);
    let pair = min(0.006,r*pow(fraction/(2.*f32(FAN_COUNT)),1./3.));
    return pair * pow(share,1./3.);
}

fn impact_station(quad: u32, height: f32) -> f32 {
    return array(1.,1.,0.,0.27,0.59,0.86,1.)[quad+u32(height)*u32(quad>=2u)];
}

// Carry a free drop forward with linearized drag at the launch speed.
// Preserve its projected cross section under subpixel filtering and
// the directional blur of the exposure.
fn impact_bead(origin: vec3f, launch: vec3f, level: f32, age: f32, radius: f32, cover: f32, seed: f32,
               vertex: u32, empty: SprayVertex) -> SprayVertex {
    if age <= 0.0 || cover <= 0.0 {return empty;}
    let air = spray_parameters().zw;
    let relative = launch - vec3f(air.x,0.0,air.y);
    let tau = clamp(radius / (0.000216 * max(0.01,length(relative))),0.018,2.0);
    let drag = exp(-age/tau);
    let travel = tau * (1.0-drag);
    let due = vec3f(air.x,-9.81*tau,air.y);
    let velocity = (launch-due)*drag + due;
    let world = origin + (launch-due)*travel + due*age;
    if world.y <= level-radius {return empty;}
    let m = view.view_proj;
    var clip = m*vec4f(world,1.0);
    if clip.w <= 0.12 {return empty;}
    let focus = length(vec3f(m[0].y,m[1].y,m[2].y));
    let aspect = length(vec3f(m[0].x,m[1].x,m[2].x)) / max(focus,1e-6);
    let corner = 2.0*impact_corner(vertex)-1.0;
    let tip = m*vec4f(velocity,0.0);
    let trail = (tip.xy-clip.xy*(tip.w/clip.w))*vec2f(1.0,aspect)*min(0.003,0.19*water.crest_now.group.w);
    let along = normalize(trail+vec2f(1e-6,0.0));
    let across = vec2f(-along.y,along.x);
    let projected = radius * focus;
    let minor = max(projected,water.crest_now.hulls[0].w * clip.w);
    // Match the projected area of a circular disk swept by one full trail.
    let major = minor + (2.0/3.14159265)*length(trail) / aspect;
    let disk = along * (corner.x * major) + across * (corner.y * minor);
    clip = vec4f(clip.xy + disk*vec2f(aspect,1.),clip.zw);
    let opacity = cover * projected*projected/(major*minor) * smoothstep(-radius,2.*radius,world.y-level);
    return SprayVertex(clip,corner,opacity,world,11.+seed);
}

// The root follows the moving water. The detached lip retains its
// launch velocity even when another wave arrives underneath.
fn impact_anchor(p: vec3f, h: f32, radius: f32) -> vec3f {
    if h>=0.68 {return p;}
    let level=clamp(wake_at(p.xz,0.0).x,-2.5*radius,0.79*radius);
    return p+vec3f(0.,level*(1.-smoothstep(0.,0.68,h)),0.);
}

// The advancing foot, the climbing wall and its overturned lip carry
// one continuous disturbance. Thinner sectors fold into the closing
// cavity sooner, leaving ribs behind.
fn crown_section(r: f32, u: f32, hole: bool, a: f32, phase: f32, age: f32, h: f32) -> vec3f {
    let t = age * sqrt(9.81/r);
    let run = age * u / r;
    let turn = a+0.131*sin(3.*a+phase)+0.083*cos(4.*a-0.38*phase);
    let lobes = sin(5.*turn+phase)+0.7*cos(9.*turn-1.6*phase)+0.47*sin(14.*a-2.*phase);
    let rim = cos(17.*a+phase)+0.8*sin(21.*a-0.3*phase);
    let rise = smoothstep(0.05,1.55,run);
    let fold = smoothstep(0.47,1.66,t+0.12*lobes+0.049*rim);
    let speed = u*select(0.82,0.49,hole)*(1.0+sqrt(rise)*(0.167*lobes+0.065*rim));
    let crest = age*(speed-4.905*age);
    let root = r*(0.54+0.63*(1.-exp(-1.68*run)));
    let outflow = age*u*select(0.52,0.30,hole);
    let curl = min(0.18*r,0.21*max(0.,crest));
    let lower = h*(0.68+0.32*h);
    let upper = smoothstep(0.60,1.0,h);
    let waist = sin(3.14159265*h);
    let windup = waist*cos(3.4*t+turn*3.);
    var span = root+outflow*(0.15+0.32*lower+0.53*upper)+r*rise*(0.13*windup+0.071*lobes+0.052*rim)*h;
    let lip = smoothstep(0.87,1.,h);
    var y = mix(-0.15*r,crest,h*(1.73-0.73*h)) - curl*lip;
    if hole {
        let moving = smoothstep(0.90,2.06,t);
        // Air drawn in behind the wall necks it below the rolling lip.
        // Leave the bottom anchored on the expanding cavity.
        let throat = 0.37*waist + 0.13*windup + 0.065*lobes*(1.-h);
        let skirt = 0.45*(1.-h)*(1.-h);
        span += r*rise*(skirt-throat+0.083*rim*h);
        span *= 1.-mix(0.91*moving,0.96*fold,h);
        y *= 1.-0.50*fold;
    }
    return vec3f(span,y,crest);
}

// Radius of the cut hull along this launch direction. The diagonal
// supports trim the corners of rounder sections in body coordinates.
fn impact_boundary(path: vec4f, radial: vec2f) -> f32 {
    let len = length(path.xy);
    let axis = path.xy / len;
    let d = abs(vec2f(dot(radial,axis),dot(radial,vec2f(-axis.y,axis.x))))/vec2f(len,-path.z);
    return 1.0 / max(max(d.x,d.y), (d.x+d.y)/path.w);
}

fn impact_vertex(parcel:SprayParcel,path:vec4f,instance:u32,vertex:u32,age:f32,empty:SprayVertex)->SprayVertex{
    let lane=instance%FAN_COUNT;
    if path.z>0. {return swept_impact(parcel,path,lane,vertex,age,empty);}
    let hole=parcel.drift_cover_seed.x < 0.;
    let r=abs(parcel.drift_cover_seed.x);
    let unit=sqrt(r/9.81);
    let quad=vertex/6u;
    if hole && age>=1.86*unit && quad>=3u {
        return cavity_jet(parcel,lane,vertex,age,empty);
    }
    let velocity=impact_velocity(parcel);
    let u=velocity.y;
    let drop=quad<2u;
    let time=age/unit;
    let travel=u*age/r;
    let oblique=parcel.drift_cover_seed.w>=193.;
    let release=select(travel,min(travel,time*2.1),oblique);
    let decay=select(smoothstep(1.43,3.8,release),smoothstep(1.21,1.84,time),hole);
    if !drop && decay>=1. {return empty;}
    let key=fract(parcel.drift_cover_seed.w);
    let phase=19.*key;
    let corner=impact_corner(vertex);
    var seed=vec3f(0.);
    var start=age;
    if drop {
        seed=impact_seed(lane,quad,key);
        start=unit*(0.19+0.69*seed.y)*min(1.,u/sqrt(9.81*r));
        if age<=start {return empty;}
    }
    let angle=6.28318530718*(f32(lane)+select(corner.x,seed.x,drop))/f32(FAN_COUNT);
    let radial=vec2f(cos(angle),sin(angle));
    let h=impact_station(quad,corner.y);
    let section=crown_section(r,u,hole,angle,phase,start,h);
    var span=section.x;
    if path.z<0. {
        span += impact_boundary(path,radial)-r*(0.54+0.47*(1.-exp(-1.68*start*u/r)));
    }
    let p=parcel.origin_time.xz + radial*span + velocity.xz*(start*h);
    let world=impact_anchor(vec3f(p.x,parcel.origin_time.y+section.y,p.y),h,r);
    let capillary=sqrt(0.0728/(1000.*9.81));
    let strength=smoothstep(capillary,4.*capillary,r)*smoothstep(0.15,1.26,u);
    if drop {
        let t=age-start;
        if section.z<=0. {return empty;}
        let upward=section.z/start-4.905*start+u*(0.36*seed.z-0.065);
        let horizontal=velocity.xz+radial*u*(0.15+0.32*seed.x);
        let launch=vec3f(horizontal.x,upward,horizontal.y);
        let radius=bead_radius(r,0.048,lane,quad,key);
        let opacity=strength*smoothstep(0.,0.013,t);
        return impact_bead(world,launch,parcel.origin_time.y,t,radius,opacity,seed.x,vertex,empty);
    }
    let fade=smoothstep(0.,0.38*r,section.z)*(1.-decay);
    return SprayVertex(view.view_proj*vec4f(world,1.),vec2f(angle,h),strength*fade,world,7.+key);
}
