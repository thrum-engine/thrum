// The same pressure path feeds both contact renderers. Emit two sides
// along the path and parameterize the ejected film by its flight time.
fn swept_impact(parcel:SprayParcel,path:vec4f,lane:u32,vertex:u32,age:f32,life:f32,empty:SprayVertex)->SprayVertex{
    let r=parcel.drift_cover_seed.x;
    let run=length(path.xy);
    let tangent=path.xy/run;
    let index=lane%(FAN_COUNT/2u);
    let side=select(-1.,1.,lane>=FAN_COUNT/2u);
    let across=side*vec2(-tangent.y,tangent.x);
    let velocity=impact_velocity(parcel);
    // Dilute the work over the longer, partly wetted channel.
    let scale=inverseSqrt(1.+0.38*run/r);
    let speed=scale*velocity.y;
    let key=fract(parcel.drift_cover_seed.w)+0.29*side;
    let seed=fract(vec3(0.413,0.784,0.617)*f32(lane)+(key+f32(vertex/6u))*vec3(3.21,6.17,0.46));
    let corner=array(vec2(0.,0.),vec2(1.,0.),vec2(0.,1.),
                     vec2(0.,1.),vec2(1.,0.),vec2(1.,1.))[vertex%6u];
    let bead=vertex>=24u;
    let within=select(f32(vertex/12u)+corner.x,f32(vertex/6u)-4.+seed.x,bead);
    let sample=(2.*f32(index)+within)/f32(FAN_COUNT);
    let s=sample*select(min(1.,age/path.z),1.,bead);
    let elapsed=max(0.,age-s*path.z);
    let along=s*run/r;
    let turn=along+key*41.;
    let peaks=sin(3.7*turn)+0.63*cos(7.5*turn)+0.36*sin(13.71*turn);
    let peak=clamp(path.w,0.18,0.82);
    let shape=smoothstep(0.,peak,s)*(1.-smoothstep(peak,1.,s));
    let strength=0.36+0.64*sqrt(shape);
    let lift=speed*strength*(0.89+0.116*peaks);
    let origin=parcel.origin_time.xz+s*path.xy;
    let lateral=speed*(0.48+0.049*peaks);
    // The thin front, which is expelled last, still carries the
    // motion of the body. The broad region behind it comes up later.
    let lead=smoothstep(0.65,1.,s);
    let forward=scale*velocity.xz + tangent*(lead*min(0.44*run/path.z,0.62*velocity.y));
    if bead {
        if elapsed<=0. {return empty;}
        let start=origin+across*r*(0.51+0.21*seed.z);
        let flight=lift*(1.12+0.53*seed.y);
        let tag=128.+clamp(round(flight*4.),1.,40.)+seed.x;
        let density=0.86*strength*smoothstep(0.38,1.35,speed);
        let drift=forward+across*lateral*(0.8+0.53*seed.z);
        let fan=SprayParcel(vec4(start.x,parcel.origin_time.y,start.y,0.),vec4(drift,density,tag));
        // Two drops per sector, sharing 0.8% of the displaced volume.
        let radius=min(0.006,r*pow(0.008/(4.*f32(FAN_COUNT)),1./3.));
        return spray_fan(fan,vertex,elapsed,min(life-s*path.z,2.*flight/9.81),empty,radius);
    }
    let h=(f32((vertex/6u)%2u)+corner.y)*0.5;
    let t=h*elapsed;
    let time=elapsed*sqrt(9.81/r);
    // The thin leading lip turns out as the thicker root follows
    // the expanding contact. It returns under gravity and tears away.
    let root=r*(0.38+0.47*(1.-exp(-elapsed*speed/r)));
    let curve=0.56+0.44*h+0.44*sin(3.141593*h)*cos(1.7*time+0.4*peaks);
    let offset=origin+across*(root*(1.-0.18*h)+lateral*t*curve)+forward*t;
    let height=t*(lift*(1.+0.10*h)-4.905*t)-r*0.17*(1.-h);
    let world=vec3(offset.x,parcel.origin_time.y+height,offset.y);
    let clip=view.view_proj*vec4(world,1.);
    let exposed=smoothstep(0.,0.17*r,elapsed*(lift-4.905*elapsed));
    let strength0=exposed*smoothstep(0.28,1.8,speed)*smoothstep(0.0027,0.0136,r);
    let strength1=strength0*(1.-smoothstep(0.49,1.96,time))*sqrt(strength);
    return SprayVertex(clip,vec2(along,h),strength1,world,10.+fract(key));
}
