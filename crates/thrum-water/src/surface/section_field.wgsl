// The third coordinate is phase, with the incident crest's alongshore
// delay. Grid distances use cell widths. Transform derivatives back
// to world space before reflecting a ray or applying Snell's law.
struct Hollow {
    point:vec3<f32>, // corrected on the solved boundary
    support:f32,
    axis:vec2<f32>,
    shear:f32,
    cell:f32,
}
struct Wall {
    normal:vec3<f32>,
    travel:f32,
    weight:f32,
}

fn inside_chart(p:vec3<f32>)->bool {
    return all(p>=vec3(0.)) && all(p<vec3(96.,48.,64.));
}

fn edge_weight(p:vec3<f32>)->f32 {
    let edge=min(p,vec3(96.,48.,64.)-p);
    return smoothstep(0.,4.,min(edge.x,min(edge.y,edge.z)));
}

fn section_point(h:Hollow,d:vec3<f32>)->vec3<f32> {
    return vec3(dot(d.xz,h.axis),d.y,h.shear*dot(d.xz,vec2(-h.axis.y,h.axis.x)));
}

fn cavity_interpolate(h:Hollow,p:vec3<f32>,k:mat2x4<f32>)->vec4<f32> {
    let f=fract(p);
    let slice=mix(k[0],k[1],f.z);
    let horizontal=mix(slice.xz,slice.yw,f.x);
    let vertical=mix(slice.xy,slice.zw,f.y);
    let diff=k[1]-k[0];
    let dt=mix(mix(diff.x,diff.y,f.x),mix(diff.z,diff.w,f.x),f.y);
    let across=vertical.y-vertical.x;
    let rise=horizontal.y-horizontal.x;
    let xz=h.axis*across+vec2(-h.axis.y,h.axis.x)*(h.shear*dt);
    return vec4(xz.x,rise,xz.y,mix(horizontal.x,horizontal.y,f.y));
}

fn cavity_distance(h:Hollow,p:vec3<f32>)->vec4<f32> {
    return cavity_interpolate(h,p,cavity_read(vec3<u32>(p)));
}

// The transported gas column reaches the first free surface from
// the bed. The far side of the hollow cannot carry that same gas.
fn attached_water(h:Hollow)->f32 {
    var gap=0.;
    var t=0.;
    for(var i=1u;i<=6u;i++) {
        t+=f32(i);
        let q=h.point-vec3(0.,t,0.);
        if q.y<0. {break;}
        gap=max(gap,cavity_distance(h,q).w);
        if gap>=1.5 {break;}
    }
    return 1.-h.support*smoothstep(0.,1.5,gap);
}

// The rear interface can open into the barrel instead of the sky.
// Check a widening cone in air, in cells. We need the open fraction
// here, not the exact position and normal of another interface.
fn sky_from_barrel(h:Hollow,origin:vec3<f32>,ray:vec3<f32>,variance:f32)->f32 {
    let dir=section_point(h,ray);
    let slope=sqrt(max(1.e-6,variance));
    var covered=0.;
    var t=1.5;
    for(var i=0u;i<5u;i++) {
        let q=origin+dir*t;
        if !inside_chart(q) {break;}
        let width=max(0.25,t*slope);
        let shade=1.-smoothstep(-width,width,cavity_distance(h,q).w);
        covered=max(covered,edge_weight(q)*shade);
        if covered>=1. {break;}
        t=t*2.+0.5;
    }
    return 1.-covered;
}
