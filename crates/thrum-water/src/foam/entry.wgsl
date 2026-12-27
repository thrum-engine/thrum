// The same pressure path feeds both contact renderers. Emit two sides
// along the path and parameterize the ejected film by its flight time.
fn swept_impact(parcel:SprayParcel,path:vec4f,lane:u32,vertex:u32,age:f32,empty:SprayVertex)->SprayVertex{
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
    let quad=vertex/6u;
    let corner=impact_corner(vertex);
    let bead=quad<2u;
    let unit=sqrt(r/9.81);
    if !bead && age>=path.z+2.17*unit {return empty;}
    var seed=vec3f(0.);
    if bead {seed=impact_seed(lane,quad,key);}
    let sample=(f32(index)+select(corner.x,seed.x,bead))/f32(FAN_COUNT/2u);
    let s=sample*select(min(1.,age/path.z),1.,bead);
    let elapsed=max(0.,age-s*path.z);
    let along=s*run/r;
    let turn=along*inverseSqrt(1.+0.018*run*run/(r*r))+key*29.;
    let peaks=sin(3.1*turn)+0.63*cos(4.5*turn)+0.36*sin(6.41*turn);
    let peak=clamp(path.w,0.18,0.82);
    let shape=smoothstep(0.,peak,s)*(1.-smoothstep(peak,1.,s));
    let strength=0.46+0.54*sqrt(shape);
    let lift=speed*strength*(0.88+0.087*peaks);
    let origin=parcel.origin_time.xz+s*path.xy;
    let lateral=speed*(0.56+0.075*peaks+0.132*sin(3.21*turn+side));
    // The thin front, which is expelled last, still carries the
    // motion of the body. The broad region behind it comes up later.
    let lead=smoothstep(0.59,1.,s);
    let forward=scale*velocity.xz+tangent*(lead*min(0.32*run/path.z,0.434*velocity.y)+0.057*speed*peaks);
    let h=impact_station(quad,corner.y);
    let start=select(elapsed,unit*(0.16+0.59*seed.y)*min(1.,lift/sqrt(9.81*r)),bead);
    if bead && elapsed<=start {return empty;}
    let t=h*start;
    let time=start/unit;
    let root=r*(0.38+0.47*(1.-exp(-start*speed/r)));
    let curve=0.42+0.58*h+0.38*sin(3.141593*h)*cos(1.7*time+0.4*peaks);
    let curl=min(0.29*r,0.26*lift*t)*smoothstep(0.61,1.,h)*(0.93+0.27*peaks);
    let offset=origin+across*(root*(1.-0.18*h)+lateral*t*curve+curl)+forward*t;
    let height=t*(lift*(1.+0.13*(1.-h))-4.905*t)-r*0.17*(1.-h)-0.63*curl;
    let world=impact_anchor(vec3(offset.x,parcel.origin_time.y+height,offset.y),h,r);
    if bead {
        let flight=elapsed-start;
        if height<=0. {return empty;}
        let up=lift*(1.09+0.32*seed.x)-9.81*start;
        let drift=forward+across*lateral*(0.68+0.65*seed.z);
        let density=strength*smoothstep(0.38,1.35,speed)*smoothstep(0.,0.007,flight);
        // Two drops per sector, sharing at most 0.8% of the displaced volume.
        let radius=min(0.006,r*pow(0.008/(4.*f32(FAN_COUNT)),1./3.))*(0.43+0.57*seed.z);
        return impact_bead(world,vec3f(drift.x,up,drift.y),parcel.origin_time.y,flight,radius,density,seed.y,vertex,empty);
    }
    let clip=view.view_proj*vec4(world,1.);
    let exposed=smoothstep(0.,0.17*r,elapsed*(lift-4.905*elapsed));
    let strength0=exposed*smoothstep(0.28,1.8,speed)*smoothstep(0.0027,0.0136,r);
    let strength1=strength0*(1.-smoothstep(0.62,2.17,time))*(0.41+0.59*sqrt(strength));
    return SprayVertex(clip,vec2(along,h),strength1,world,10.+fract(key));
}
