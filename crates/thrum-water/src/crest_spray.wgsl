@group(1) @binding(0) var spray_depth: texture_depth_2d;

struct SprayVertex {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) coverage: f32,
    @location(2) world: vec3<f32>,
    @location(3) @interpolate(flat) seed: f32,
}

// A parcel carries a short fan of mist and droplets. Resolve their
// ballistic paths at presentation time, with no particle readback.
fn spray_fan(parcel: SprayParcel, vertex: u32, age: f32, life: f32, empty: SprayVertex, drop_radius: f32) -> SprayVertex {
    let code = parcel.drift_cover_seed.w;
    let salt = fract(code);
    let fan = vertex / 6u;
    let flung=code>=BOW_FAN;
    let strike=code>=384.0 && !flung;
    let rim=code>=256.0 && code<384.0;
    let contact=(code>=128.0 && code<192.0) || flung;
    let crown=code>=64.0;
    let shore=code>=4.0 && !crown;
    // The stagger and lifetime belong to a column. Give each of its
    // successive ejections fresh directions without steering it in flight.
    let base = select(salt, fract(salt + 0.75487766*parcel.origin_time.w), shore);
    let h = fract(vec3(11.9, 47.7, 27.1) * base + f32(fan) * vec3(0.319, 0.741, 0.215));
    // Six diameter classes (0.10, 0.20, 0.40, 0.80, 1.4 and 2.4 mm).
    // Representative terminal speeds in air at 20 C from table 3-1,
    // NASA 19790017494. A constant effective drag matches the fall speed
    // of each class. It approximates the drag just after ejection.
    let bin=min(fan,5u);
    let mist_classes = 3u;
    let drops = bin >= mist_classes;
    let terminal=array(0.256,0.710,1.60,3.25,5.17,7.27)[bin];
    let radial = 2.0 * h.xy - 1.0;
    let wind=spray_parameters().zw;
    let relative=parcel.drift_cover_seed.xy-wind;
    // The overturning edge has its own moving release points. Estimate
    // initial velocity spread from the dynamic pressure of the passing
    // air, then integrate with each diameter's own wind response.
    let spread_speed=sqrt(1.225/1000.0)*length(relative);
    let family = select(select(4., 64., crown), 128., contact);
    let origin = select(select(family, 384., strike), BOW_FAN, flung);
    let kick = select((floor(code) - origin) * 0.25, spread_speed, rim);
    var lift=select(kick*(0.47+0.47*h.z),(floor(code)-320.0)*0.25+(2.0*h.z-1.0)*spread_speed,rim);
    var velocity=parcel.drift_cover_seed.xy+select(0.25,1.0,rim)*kick*radial;
    if flung {
        // The hull already supplied the spread in its own frame.
        velocity = parcel.drift_cover_seed.xy;
        lift = kick * (0.68 + 0.32 * h.z);
    } else if shore {
        // Isotropic turbulent velocities escaping the free surface.
        // On the upper hemisphere, cos(theta) is uniform. The mean
        // square vertical speed is thus 2k/3 as in roller_release.
        let phi = 6.28318531 * base + 2.39996323 * f32(fan);
        let plane = kick * sqrt(max(0.,1.-h.z*h.z));
        velocity = parcel.drift_cover_seed.xy + plane*vec2(cos(phi),sin(phi));
        lift = kick*h.z;
    } else if strike {
        // A grazing collision ejects water primarily along the receiving
        // surface. A steeper one opens a wider fan. Rotate the velocity,
        // keeping the speed of the incident water in the local frame.
        let plane=length(parcel.drift_cover_seed.xy);
        let speed=length(vec2(plane,kick));
        let angle=min(1.57079633,2.*h.z*atan2(kick,max(0.001,plane)));
        let forward=parcel.drift_cover_seed.xy/max(0.001,plane);
        let sideways=vec2(-forward.y,forward.x);
        let yaw=radial.y*atan2(kick,max(0.001,plane));
        velocity=speed*cos(angle)*(cos(yaw)*forward+sin(yaw)*sideways);
        lift=speed*sin(angle);
    }
    let seconds=age-select(0.04,0.0,rim || strike)*h.y;
    if seconds < 0.0 { return empty; }
    let progress = seconds / life;
    let envelope = smoothstep(0.0, 0.055, progress) * (1.0 - smoothstep(0.35, 1.0, progress));
    let alpha = envelope * parcel.drift_cover_seed.z * select(1.0,0.74,contact && !drops);
    if alpha < 0.014 { return empty; }
    let tau=terminal/9.81;
    // A plunging jet first throws a connected sheet. While the pocket
    // feeds it the material follows gravity together. Approximate
    // fragmentation over one passage of the jet across the cavity.
    // Individual drops then inherit position and velocity continuously.
    let detach=spray_parameters().y*(0.5+0.5*h.x);
    // A bow fan travels with the sheet for part of its ascent.
    // Applying air drag at the hull would carry fine mist through it.
    let crossing = bow_breakup(relative, lift);
    let separate = select(detach, (0.55 + 0.45 * h.x) * min(crossing, lift / 9.81), flung);
    let linked = select(0., min(seconds, separate), strike || flung);
    let free=seconds-linked;
    let drag=exp(-free/tau);
    let travel=tau*(1.0-drag);
    // A contact fan starts at the sampled waterline. Its angular spread
    // opens over the flight instead of appearing a radius off the hull.
    let wide=select(0.13,min(0.13,0.25*kick*seconds),shore);
    let width=select(select(wide,0.04,rim || strike),min(0.10,0.66*seconds),contact);
    let drift=velocity*linked+wind*free+(velocity-wind)*travel+width*radial;
    let departure=lift-9.81*linked;
    let rise=linked*(lift-4.905*linked)+(departure+9.81*tau)*travel-9.81*tau*free;
    // One air fluctuation per rim parcel. Each diameter responds to
    // that same fluctuation through its own drag time. The coefficient
    // of wind in the flight above is free - travel, initially zero.
    let gust = select(vec3(0.), 2. * fract(base * vec3(17., 29., 41.)) - 1., rim || shore) * spread_speed;
    let wind_time = free - travel;
    let world = parcel.origin_time.xyz + vec3(drift.x, rise, drift.y) + gust * wind_time;
    var clip = view.view_proj * vec4(world, 1.0);
    if clip.w <= 0.12 { return empty; }
    let corner = array(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0),
        vec2(-1.0, 1.0), vec2(1.0, -1.0), vec2(1.0, 1.0))[vertex % 6u];
    let plane=wind+(velocity-wind)*drag;
    let velocity3 = vec3(plane.x, (departure+9.81*tau)*drag-9.81*tau, plane.y) + gust * (1. - drag);
    // Each plume is a population. Propagate its spread by the
    // derivative of the trajectory with respect to the drag time.
    // Rain-sized drops instead sweep their path during the exposure.
    let sensitivity=1.0-drag*(1.0+free/tau);
    let dx=(velocity-wind)*sensitivity;
    let dy=(departure+terminal)*sensitivity+9.81*(travel-free);
    let spread = 0.36 * tau * (vec3(dx.x, dy, dx.y) - gust * sensitivity);
    let resolved = drops && (drop_radius > 0. || flung);
    let exposure = select(0.25 * water.crest_now.group.w, min(0.002, 0.125 * water.crest_now.group.w), resolved);
    // A continuous column has a range of release ages. Stretch
    // the fine plume along its flight as it leaves the outlet.
    let trail=select(vec3(0.),velocity3*min(0.065,seconds*0.5),shore);
    let extent=select(spread+trail,velocity3*exposure,drops);
    let tip=view.view_proj*vec4(world+extent,1.0);
    let projected=tip.xy/max(0.1,tip.w)-clip.xy/clip.w;
    let m=view.view_proj;
    let lens=length(vec3(m[0].y,m[1].y,m[2].y));
    let aspect=length(vec3(m[0].x,m[1].x,m[2].x))/max(1e-6,lens);
    let screen_extent=projected*vec2(1.0,aspect);
    let axis=normalize(screen_extent+vec2(0.000001,0.0));
    let normal=vec2(-axis.y,axis.x);
    let expansion=0.19*kick*travel;
    let half_wave=3.14159265*sqrt(0.0728/(1000.0*9.81));
    let spreading=length(vec2(half_wave,spread_speed*travel));
    let jet=select(0.28,min(0.24,0.08+0.33*kick*seconds),shore);
    let ejected = length(vec3(0.068, 0.14*kick*travel, spread_speed*wind_time));
    let plume=select(select(select(jet,0.19,crown),0.105,contact)+expansion,spreading,rim);
    let mist_radius = select(plume, ejected, flung);
    let bundle=select(0.0045+0.006*h.x,select(drop_radius,0.25*BOW_STREAM,flung)*(0.64+0.63*h.x),resolved);
    let angle=select(mist_radius,bundle,drops)*lens/clip.w;
    // The full diameter covers at least 1.4 pixels at the current resolution.
    let radius=select(angle,max(angle,water.crest_now.hulls[0].w),resolved);
    var major = min(0.32, radius + length(screen_extent) / aspect);
    var minor = min(0.32, radius);
    if (rim || shore) && !drops {
        // The launch spread saturates as fine mist comes up to wind
        // speed. Air motion then mixes it across the flight. Use the
        // relative excursion of opposite gusts as a width scale.
        // Redistribute the same projected area towards a round puff.
        let area = major * minor;
        let eddy = 2. * spread_speed * wind_time * lens / clip.w;
        let room = minor * (major - minor);
        let mix_fraction = eddy * eddy / max(room + eddy * eddy, 1.e-12);
        minor = sqrt(minor * minor + mix_fraction * room);
        major = area / max(minor, 1.e-10);
    }
    // A long streak has the same optical cross section as the bundle.
    var density = select(1.0, minor / max(major, 1.e-6), drops || shore || flung);
    if resolved {
        if rise < -bundle {return empty;}
        density *= min(1.,angle*angle/(radius*radius));
    }
    if strike && !drops {
        // Each of the three mist classes spans part of the fan. Let
        // their directions spread for the same flight as their centres,
        // up to one plume radius. Bound the covered area to twice the
        // original and dilute the mist to keep its optical cross section.
        let area = major * minor;
        let spread_radius = (linked + travel) * (kick / f32(mist_classes)) * lens / clip.w;
        let grown = length(vec2(minor, min(minor, spread_radius)));
        major = min(0.32, major + (grown - minor));
        minor = min(0.32, grown);
        density = area / max(major * minor, 1.e-10);
    }
    var disk=corner.x*major*axis+corner.y*minor*normal;
    if shore && !drops {
        // A roller vents across an area. Project the horizontal
        // spread of a metre-wide patch and the extra wind shear
        // over the plume. Retain the optical cross section.
        let lateral=normalize(vec2(m[1].y*aspect,-m[1].x)+vec2(1.e-6,0.));
        let span=length(vec2(dot(lateral,axis)*major,dot(lateral,normal)*minor));
        let width_m=length(vec2(0.5,2.*spread_speed*wind_time));
        let gain=length(vec2(1.,width_m*lens/(clip.w*max(1.e-6,span))));
        disk+=lateral*dot(lateral,disk)*(gain-1.);
        density/=gain;
    }
    let ndc=disk*vec2(aspect,1.0);
    clip=vec4(clip.xy+ndc*clip.w,clip.zw);
    let kind=select(select(2.0,4.0,drops),5.0,resolved);
    let fade=select(smoothstep(0.19,1.30,clip.w),smoothstep(0.12,0.31,clip.w),resolved);
    return SprayVertex(clip, corner, density * alpha * fade, world, kind + h.z);
}

// The tag carries the horizontal fraction of the launch and its bearing.
// Split the speed by direction so an oblique entry cannot add energy.
fn impact_velocity(parcel: SprayParcel) -> vec3f {
    let code = parcel.drift_cover_seed.w;
    let u = parcel.drift_cover_seed.y;
    let across = (floor(code) - 192.) / 63.;
    if across == 0. { return vec3(0., u, 0.); }
    let bearing = fract(code) * 6.2831853;
    return u * vec3(across * cos(bearing), sqrt(max(0., 1. - across * across)), across * sin(bearing));
}

// The earliest sheet of a vertical impact leaves the surface as an
// expanding annulus. Its edge and detached drops follow the same launch.
fn impact_sheet(parcel: SprayParcel, lane:u32,vertex:u32,age:f32)->SprayVertex{
    let uv=array(vec2(0.0,0.0),vec2(1.0,0.0),vec2(0.0,1.0),
                 vec2(0.0,1.0),vec2(1.0,0.0),vec2(1.0,1.0))[vertex];
    let ring=f32(lane)+uv.x;
    let a=6.2831853*ring/f32(FAN_COUNT);
    let direction=vec2(cos(a),sin(a));
    let radius=abs(parcel.drift_cover_seed.x);
    let velocity=impact_velocity(parcel);
    let u=velocity.y;
    let noise=fract(parcel.drift_cover_seed.w);
    let cavity = parcel.drift_cover_seed.x < 0.;
    let phase=19.0*noise;
    let edge=0.76+0.12*sin(7.0*a+phase)+0.08*cos(13.0*a-1.6*phase)+0.045*sin(27.0*a-2.0*phase);
    let speed=u*edge*select(1.,0.65,cavity);
    let lift=age*(speed-4.905*age);
    let t=age*u/max(0.01,radius);
    var span=radius*(0.39+0.38*uv.y+0.29*log(1.0+t))+age*u*uv.y*0.19;
    let time = age*sqrt(9.81/radius);
    if cavity {
        // The rim expands with the entering body, then rolls back
        // towards the throat as the cavity closes.
        let width = radius * (1.-smoothstep(0.82,2.1,time));
        let base = width * (0.50 + 0.39*min(t,1.3));
        let lip = width*(0.82+0.26*edge)+speed*age*0.68*max(0.,1.-0.45*time);
        span = mix(base,lip,uv.y);
    }
    let y=mix(-0.2*radius,max(-0.1*radius,lift),uv.y);
    // The top edge travels with the stone's impulse, the root with the pool.
    let travel=velocity.xz*(age*uv.y);
    let world=parcel.origin_time.xyz+vec3(span*direction.x+travel.x,y,span*direction.y+travel.y);
    let clip=view.view_proj*vec4(world,1.0);
    let oblique=parcel.drift_cover_seed.w>=193.;
    let release=select(select(t,min(t,time*2.1),oblique),time*1.94,cavity);
    let fading=smoothstep(0.0,0.12*radius,lift)*(1.0-smoothstep(0.85,3.8,release));
    // The projected area of this connected sheet already shrinks with
    // the opening. Only the mist needs the population coverage. A strike
    // below a few capillary lengths cannot support a connected sheet.
    let capillary = sqrt(0.0728 / (1000. * 9.81));
    let connected = smoothstep(capillary, 5. * capillary, radius) * smoothstep(0.28, 1.8, u);
    return SprayVertex(clip,vec2(a,uv.y),fading*connected,world,7.0+noise);
}

fn impact_vertex(parcel:SprayParcel,path:vec4f,instance:u32,vertex:u32,age:f32,life:f32,empty:SprayVertex)->SprayVertex{
    let lane=instance%FAN_COUNT;
    if path.z>0. {return swept_impact(parcel,path,lane,vertex,age,life,empty);}
    if vertex<6u {return impact_sheet(parcel,lane,vertex,age);}
    if parcel.drift_cover_seed.x < 0. && vertex >= 18u {
        return cavity_jet(parcel, lane, vertex, age, empty);
    }
    // Each fan already spans the circumference. Use four mist plumes,
    // a connected crown, and individual droplets around the full rim.
    if vertex < 12u && lane % (FAN_COUNT / 4u) != 0u {return empty;}
    let velocity=impact_velocity(parcel);
    let u=velocity.y;
    let r=abs(parcel.drift_cover_seed.x);
    let key=fract(parcel.drift_cover_seed.w);
    let p=fract(vec3(0.618,0.324,0.143)*f32(lane)+key*vec3(3.21,6.17,0.4));
    let theta=6.2831853*(f32(lane)+p.x)/f32(FAN_COUNT);
    let radial=vec2(cos(theta),sin(theta));
    let centre=vertex>=30u;
    let rim=select(0.74+0.74*p.z,0.49+0.53*p.z,parcel.drift_cover_seed.x < 0.);
    let lift=u*select(rim,0.88+0.47*p.y,centre);
    let start=select(0.0,sqrt(r/9.81),centre);
    if age<start {return empty;}
    let origin=parcel.origin_time.xyz+vec3(radial.x,0.0,radial.y)*r*select(0.54+0.32*p.y,0.08,centre);
    let launch=radial*u*select(0.24+0.52*p.x,0.09,centre)+velocity.xz;
    // Reserve five percent of the affected hemisphere for the four
    // resolved drops per lane. Their area already shrinks with the strike,
    // so only the unresolved mist still needs the population coverage.
    // Large strikes reach the original clump size. Surplus water
    // remains with the crown rather than forming outsized droplets.
    let drop_radius = min(0.009, r * pow(0.05/(8.0*f32(FAN_COUNT)),1.0/3.0));
    let density=select(0.21*parcel.drift_cover_seed.z,0.93*smoothstep(0.3,1.6,u),vertex>=12u);
    let kick=128.0+clamp(round(lift*4.0),1.0,40.0)+p.x;
    let fan=SprayParcel(vec4(origin,0.0),vec4(launch,density,kick));
    return spray_fan(fan,vertex+6u,age-start,min(life-start,2.0*lift/9.81),empty,drop_radius);
}

@fragment fn spray_fragment(input: SprayVertex) -> Output {
    let world_dx = dpdx(input.world);
    let world_dy = dpdy(input.world);
    let local_dx = dpdx(input.local);
    let local_dy = dpdy(input.local);
    let local_span = abs(local_dx) + abs(local_dy);
    let dims = vec2<i32>(textureDimensions(spray_depth));
    let at = clamp(vec2<i32>(input.clip.xy), vec2(0), dims - 1);
    if input.clip.z < textureLoad(spray_depth, at, 0) - 0.000001 || water_at_lens(at) { discard; }
    var cover: f32;
    var attached = vec3(0.);
    if input.seed >= 10. {
        let arc = input.local;
        let q = arc*vec2(1.34,3.8) + fract(input.seed)*13.;
        let footprint = dot(local_span,vec2(1.34,3.8));
        let coarse = (foam_noise(q)-0.5)*inverseSqrt(1.+footprint*footprint);
        let fine = (foam_noise(3.83*q+coarse)-0.5)*inverseSqrt(1.+14.67*footprint*footprint);
        // Surface tension draws water up around holes and the free
        // edge. Stretch exposes more of the air between the ligaments.
        let small=(foam_noise(9.7*q+fine)-0.5)*inverseSqrt(1.+94.*footprint*footprint);
        let edge=arc.y-0.23*fine-0.12*coarse-0.18*small;
        let lip=smoothstep(0.80,0.92,edge);
        let wet=coarse+0.86*fine+0.58*small+0.43*input.coverage+0.10*lip-0.30;
        let film=smoothstep(-0.045,0.056,wet)*(1.-smoothstep(0.92,0.975,edge));
        let rim=max(lip,1.-smoothstep(0.02,0.15,wet));
        attached=vec3(clamp(0.26+0.59*rim+0.46*fine,0.,1.),coarse+0.56*small,fine-0.68*small);
        cover=input.coverage*film*(0.29+0.63*rim+0.25*fine);
    } else if input.seed == 9. {
        let arc = vec2(cos(input.local.x),sin(input.local.x));
        let q = arc*1.7 + input.local.y*vec2(1.43,-0.27);
        let coarse = foam_noise(q) - 0.5;
        let small = foam_noise(q*4.7+coarse)-0.5;
        let air = smoothstep(-0.17,0.28,coarse+0.94*small+0.19/(1.+abs(input.local.y)));
        attached = vec3(air,coarse,small);
        cover = input.coverage * (0.21 + 0.56*air);
    } else if input.seed >= 8. {
        // Trace the fragments to their release time so the tears
        // sweep away from the hull as the connected film breaks up.
        let arc = vec2(input.local.x, spray_seconds() - input.local.y);
        let footprint = max(local_span, vec2(0., water.crest_now.group.w));
        let widths = vec3(dot(footprint, vec2(4.1, 6.3)),
            dot(footprint, vec2(16.7, 11.7)), dot(footprint, vec2(49., 24.)));
        let contrast = inverseSqrt(1. + widths * widths);
        let envelope = (foam_noise(arc * vec2(4.1, 6.3)) - 0.5) * contrast.x;
        let small = (foam_noise(arc * vec2(16.7, 11.7) + 1.4 * envelope) - 0.5) * contrast.y;
        let fibre = (foam_noise(arc * vec2(49., 24.) + 1.1 * small) - 0.5) * contrast.z;
        let breakup = dot(vec3(envelope, small, fibre), vec3(0.24, 0.34, 0.42));
        let age = input.local.y - 0.17 * envelope;
        let connected = 1. - smoothstep(0.23, 0.41, age - 0.15 * small);
        let edge = 1. - smoothstep(0.055, 0.31, age);
        let density = smoothstep(-0.074, 0.076, breakup + 0.10 * edge - 0.036);
        attached = vec3(edge, small, fibre);
        let full = input.coverage * connected * mix(0.61 * density * density, 0.51 + 0.48 * density, edge);
        // Split optical depth evenly. Where the arcs coincide at
        // their root the combined coverage is still the original fill.
        cover = 1. - sqrt(max(0., 1. - full));
    } else if input.seed>=7.0 {
        let arc=input.local;
        let edge=foam_noise(arc*vec2(8.3,1.1)+fract(input.seed)*13.0);
        let streak=foam_noise(arc*vec2(29.3,2.1)+fract(input.seed)*41.0);
        let film=0.13+0.36*edge*edge+0.35*streak*streak;
        let torn=smoothstep(0.19,0.49,0.7*edge+0.3*streak+0.33*(1.0-arc.y));
        let rim=smoothstep(0.81,0.99,arc.y);
        cover=input.coverage*torn*(film+0.29*rim);
    } else {
        let p = input.local;
        let r = dot(p,p);
        let seed = fract(input.seed);
        if input.seed >= 5.0 {
            cover = input.coverage * (1.0 - smoothstep(0.38,1.0,r));
        } else if input.seed >= 4.0 {
            cover = input.coverage * (1.0 - smoothstep(0.05, 0.93, r));
        } else {
            let broken = mix(0.15, 1.0, foam_noise(p * vec2(4.5, 9.0) + 17.0 * input.seed));
            let contour = foam_noise(p * vec2(2.7, 3.7) + seed * 31.0);
            let grain = foam_noise(p * vec2(14.5, 17.2) + seed * 59.0);
            // A translucent plume with a diffuse root and sparse streaks
            // farther from the release. Preserve the gaps between droplets.
            let torn = smoothstep(0.21, 0.79, 0.45 * contour + 0.32 * grain + 0.23 * broken);
            let veil = 1.0 - smoothstep(0.0, 0.53 + 0.47 * contour, r);
            let flecks = smoothstep(0.69, 0.82, 0.77 * grain + 0.23 * broken);
            let veil_cover = (0.058 + 0.70 * torn * torn) * veil;
            cover = input.coverage * (veil_cover + 0.43 * flecks * veil);
        }
    }
    if cover < 0.006 { discard; }
    let sun=environment_sun_direction();
    let direct=water_sun(input.world)*point_sun_visibility(input.world);
    let diffuse=environment_diffuse(vec3(0.0,1.0,0.0));
    var irradiance=diffuse+direct*max(sun.y,0.0);
    if input.seed < 7.0 || input.seed >= 8.0 {
        // The small airborne scatterers see the solar disk even at a
        // grazing elevation. Blend diffuse multiple scattering with a
        // normalized forward lobe, strongest when viewed into the Sun.
        let v=normalize(input.world-view.camera_xyz_time.xyz);
        let g=0.68;
        let t=max(0.01,1.0+g*g-2.0*g*dot(sun,v));
        let phase=(1.0-g*g)/(t*sqrt(t));
        irradiance=diffuse+direct*mix(0.75,phase*0.25,0.62);
    }
    var mist=vec3(0.89,0.93,0.96)*irradiance/3.14159265;
    if input.seed >= 5. && input.seed < 6. {
        // The small drop reflects the bright sky along its rim. Resolve
        // a solar highlight in the projected disk, softening at minification.
        let eye = normalize(view.camera_xyz_time.xyz - input.world);
        let incoming = view.view_proj*vec4(eye+sun,0.);
        let toward_light = normalize(incoming.xy*vec2(1.,-1.)+vec2(1e-6));
        let axis = normalize(vec2(local_dx.x,local_dy.x)+vec2(1e-6));
        let cross_axis = vec2(axis.y,-axis.x);
        let highlight=0.54*vec2(dot(toward_light,axis),dot(toward_light,cross_axis));
        let offset=input.local-highlight;
        let blur=0.036+0.18*dot(local_span,local_span);
        let disk=exp(-dot(offset,offset)/blur)*(0.036/blur);
        let rim=smoothstep(0.20,0.91,dot(input.local,input.local));
        mist=mix(mist, diffuse*0.49,0.5*rim)+direct*disk*1.15;
    }
    if input.seed >= 9. {
        let v = normalize(view.camera_xyz_time.xyz - input.world);
        let face = cross(world_dx, world_dy);
        let plane = face * inverseSqrt(max(1.e-24, dot(face, face)));
        let facet = select(-plane, plane, dot(plane,v) > 0.);
        let radial = vec2(cos(input.local.x),sin(input.local.x));
        let theta = select(-radial,radial,dot(radial,facet.xz)>0.);
        let slope = vec3(theta.x*length(facet.xz),facet.y,theta.y*length(facet.xz));
        let surface=select(mix(slope,facet,0.24),facet,input.seed>=10.);
        let n = normalize(surface + 0.72*vec3(attached.y, attached.z, -attached.y));
        let ray = reflect(-v,n);
        let sky = environment_sky_radiance(normalize(vec3(ray.x,max(0.01,ray.y),ray.z)));
        let foam = (environment_diffuse(n) + direct * max(0., dot(n,sun))) * froth(1.);
        let tint = vec3(0.56,0.71,0.69)*diffuse;
        let f = water_fresnel(abs(dot(n,v)));
        let highlight = pow(max(0., dot(ray,sun)),80.);
        let reflected = f * (sky + direct * highlight * 35.);
        mist = reflected + (1.-f)*mix(tint,foam,attached.x);
    }
    if input.seed == 8. && attached.x > 0. {
        let v = normalize(view.camera_xyz_time.xyz - input.world);
        let face = cross(world_dx, world_dy);
        let sheet = face * inverseSqrt(max(1e-24, dot(face, face)));
        let up = select(-sheet, sheet, sheet.y > 0.);
        let n = normalize(up + vec3(attached.y, 0.32, attached.z));
        let reflected = reflect(-v, n);
        let sky = environment_sky_radiance(normalize(vec3(reflected.x, max(0.01, reflected.y), reflected.z)));
        let foam = (environment_diffuse(n) + direct * max(0., dot(n, sun))) * froth(1.);
        let film = mix(foam, sky, water_fresnel(abs(dot(n, v))));
        mist = mix(mist, film, attached.x * 0.80);
    }
    let uv = input.clip.xy * view_aux.viewport_inv_viewport.zw;
    let air = environment_aerial(input.world, uv);
    let lit = (mist * air.transmission + air.scatter) * environment_storage_scale();
    // The depth and velocity still belong to the opaque sheet visible
    // through the parcel. Admit fresh spray via the reactive attachment.
    return Output(vec4(lit, cover),vec2(0.0),min(1.0,3.0*sqrt(cover)));
}
