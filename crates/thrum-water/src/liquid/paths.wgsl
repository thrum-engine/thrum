// Reverse-Z intersection with the first surface in the current camera.
// Native and portable receivers use the same jittered projection and extent.
struct LocalHit { colour: vec3f, distance: f32, confidence: f32, visible:vec2i }

fn local_trace(p:vec3f, dir:vec3f, limit:f32, extent:vec2f) -> LocalHit {
    if !LIVE_BACKGROUND || limit<=0. {return LocalHit();}
    let start=view.view_proj*vec4(p,1.);
    let step=view.view_proj*vec4(dir,0.);
    var a=0.;
    var b=limit;
    var found=false;
    var value=vec4(0.);
    var confidence=0.;
    for(var i=1u; i<=9u; i++) {
        let u=f32(i)/9.;
        let t=limit*u*u;
        let clip=start+step*t;
        let uv=clip.xy/clip.w*vec2(0.5,-0.5)+0.5;
        if clip.w<=0. || any(uv<vec2(0.)) || any(uv>=vec2(1.)) { return LocalHit(); }
        let sample=textureLoad(local_background,vec2i(uv*extent),0);
        if sample.a*clip.w >= clip.z {
            b=t;
            found=true;
            value=sample;
            break;
        }
        a=t;
    }
    if !found {return LocalHit();}
    for(var i=0u;i<4u;i++) {
        let t=0.5*(a+b);
        let point=start+step*t;
        let uv=point.xy/point.w*vec2(0.5,-0.5)+0.5;
        let sample=textureLoad(local_background,vec2i(uv*extent),0);
        if sample.a*point.w >= point.z {
            b=t;
            value=sample;
        } else {
            a=t;
        }
    }
    let at=start+step*b;
    // Reject a silhouette crossing where the apparent hit would be in
    // front of the ray. Express uncertainty in view metres, including the
    // half-float depth error and the last march interval.
    let behind=at.w-at.z/max(1e-8,value.a);
    let error=0.002*at.w+(b-a)*abs(step.w);
    let uv=at.xy/at.w*vec2(0.5,-0.5)+0.5;
    let edge=min(uv,vec2(1.)-uv)*extent;
    confidence=(1.-smoothstep(error,4.*error,behind))*smoothstep(0.,3.,min(edge.x,edge.y));
    // The sample at a is still in front of the captured scene. At a
    // silhouette b may belong to a dry wall on the near side of the
    // water. One texel at a keeps the rim out of the refraction.
    let clear=start+step*a;
    let visible=(clear.xy/clear.w*vec2(.5,-.5)+.5)*extent;
    return LocalHit(value.rgb,b,confidence,vec2i(clamp(visible,vec2(0.),extent-1.)));
}

// An object in front of the second interface (such as the nozzle)
// cannot supply light behind it. When a transmitted ray missed the
// visible scene, clamp its fallback along the actual optical chord to
// the last point with a visible background. The first face passed depth.
fn clear_background(p:vec3f, exit:vec4f, pixel:vec2f, extent:vec2f) -> vec2f {
    let at=(exit.xy/exit.w*vec2(.5,-.5)+.5)*extent;
    let visible=textureLoad(local_background,vec2i(clamp(at,vec2f(0.),extent-1.)),0).a;
    if exit.w*visible<exit.z { return at; }
    let entry=view.view_proj*vec4(p,1.);
    var a=0.;
    var b=1.;
    var source=pixel;
    for(var k=0;k<4;k++) {
        let t=.5*(a+b);
        let point=mix(entry,exit,t);
        let q=(point.xy/point.w*vec2(.5,-.5)+.5)*extent;
        let z=textureLoad(local_background,vec2i(clamp(q,vec2f(0.),extent-1.)),0).a;
        if point.w*z<point.z {
            a=t;
            source=q;
        } else {
            b=t;
        }
    }
    return source;
}

struct StreamPath { length_m:f32, direction:vec3f, reflected:f32 }

// Intersect the cylinder (a sphere with zero axial motion) or a pair
// of parallel faces. Resolve the pressure modes at the exit point.
fn stream_path(n:vec3f, incoming:vec3f, motion:vec3f, diameter:f32, sheet:f32, detail:JetDetail) -> StreamPath {
    let tangent=motion-n*dot(motion,n);
    let axis=tangent*inverseSqrt(max(1e-12,dot(tangent,tangent)));
    let across=incoming-axis*dot(incoming,axis);
    let inward=max(0.,-dot(incoming,n));
    let tube=inward/max(1e-6,dot(across,across));
    let chord=mix(tube,1./max(0.35,inward),sheet);
    let back=normalize(mix(n+2.*across*tube,-n,sheet));
    var exit=back;
    if detail.strength.x>0. {
        let moving=jet_axis(n,motion);
        let turn=atan2(dot(cross(moving,n),back),dot(n,back));
        var rear=detail;
        rear.label+=vec2(turn,2.*chord*dot(incoming,moving));
        exit=corrugated(back,moving,jet_slope(rear).xy);
    }
    let air=refract(incoming,-exit,1.333);
    if dot(incoming,exit)<=0. || dot(air,air)<0.5 {
        // Total internal reflection. Return the energy to the reflected
        // environment instead of tracing a zero-length outgoing direction.
        return StreamPath(diameter*chord,reflect(incoming,exit),1.);
    }
    return StreamPath(diameter*chord,air,water_fresnel(clamp(dot(air,exit),0.,1.)));
}

// Integrate the unresolved jet corrugations over the pixel, and scatter
// the direct Sun by the same dielectric rule as the surrounding water.
fn liquid_glitter(n:vec3f, v:vec3f, l:vec3f, variance:f32, radius:f32)->f32 {
    let x=normalize(cross(n,select(vec3(0.,1.,0.),vec3(1.,0.,0.),abs(n.y)>0.88)));
    let z=cross(x,n);
    let frame=mat3x3f(x,n,z);
    let dx=dpdx(n);
    let dy=dpdy(n);
    let qx=vec2(dot(dx,x),dot(dx,z));
    let qy=vec2(dot(dy,x),dot(dy,z));
    let c=vec3(variance,0.,variance)+(qx.xxy*qx.xyy+qy.xxy*qy.xyy)/12.;
    return min(48.,solar_glitter(vec2(0.),c,v*frame,l*frame,radius));
}
