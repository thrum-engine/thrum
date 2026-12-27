struct GpuSunMapping {
    region: vec4<f32>,
    plane_drift: vec4<f32>,
    path_border: vec4<f32>,
    far: vec4<f32>,
    near: vec4<f32>,
    middle: vec4<f32>,
};

fn cloud_path_supported() -> bool {
    return cloud_field.plane_drift.w != 0.0;
}

fn atlas_tau_sized(point:vec2<f32>,region:vec4<f32>,tile:vec2<f32>,inv_size:vec2<f32>)->f32 {
    let uv=clamp((point-region.xy)/region.z,inv_size,vec2<f32>(1.0)-inv_size);
    return max(0.0,textureSampleLevel(cloud_optical_depth,aerial_sampler,(tile+uv)*0.5,0.0).r);
}
fn atlas_weight(point:vec2<f32>,region:vec4<f32>)->f32 {
    let edge=min(point-region.xy,region.xy+region.z-point);
    return smoothstep(0.0,region.z*0.15,min(edge.x,edge.y));
}

fn cloud_plane_factor(world_point:vec3<f32>)->f32 {
    let profile=cloud_field.far.z!=0.0;
    let ceiling=select(cloud_field.plane_drift.x,cloud_field.near.w,profile);
    if !cloud_path_supported() || world_point.y>=ceiling {return 1.0;}
    let direction=cloud_field.path_border.xyz;
    let rise=world_point.y-cloud_field.plane_drift.x;
    if cloud_field.far.z==2.0 {
        let span=cloud_field.region.z-cloud_field.region.x;
        let xz=world_point.xz-0.5*(cloud_field.region.zw+cloud_field.region.xy);
        let sun=vec3(direction.x,cloud_field.middle.x,direction.z);
        let focus=cloud_field.plane_drift.x-cloud_field.near.x;
        let section=cloud_section(sun,span,ceiling-cloud_field.plane_drift.x,cloud_field.far.w,focus);
        let ray=cloud_project(section,vec3(xz.x,rise,xz.y));
        let uv=cloud_uv(section,saturate(ray.xy));
        let moments=textureSampleLevel(cloud_optical_depth,aerial_sampler,uv,0.0);
        let border=max(0.001,cloud_field.path_border.w);
        var margin=vec2(border/span);
        var tau=0.0;
        if focus>0.0 {
            tau=cloud_remaining(moments.rgb,ray.z);
            // Project the border as well as the ray. A fixed fraction
            // of a tall section would fade a low Sun at the eye.
            margin.y=(border*abs(sun.y)+80.0*section.slope.x)/section.span;
            let ice=cloud_field.near.yz;
            let above=saturate((ice.y-world_point.y)/max(1.0,ice.y-ice.x));
            tau+=moments.a*above;
        } else {
            tau=cloud_layer(moments,ray.z);
        }
        let edge=min(ray.xy,1.0-ray.xy)/margin;
        let weight=smoothstep(0.0,1.0,min(edge.x,edge.y));
        return mix(exp(-max(0.0,cloud_field.far.x)),exp(-tau),weight);
    }
    var distance=0.0;
    let bend=cloud_field.far.w;
    if profile && bend>0.0 {
        // The sunward crossing has positive slope even for a
        // Sun below the tangent. Receivers below it use the datum.
        if rise>0.0 {
            let slope=abs(direction.y);
            distance=-2.0*rise/(slope+sqrt(slope*slope+4.0*bend*rise));
        }
    } else {
        distance=-rise/direction.y;
    }
    let point=world_point.xz+direction.xz*distance-cloud_field.plane_drift.yz;
    let uv=(point-cloud_field.region.xy)/(cloud_field.region.zw-cloud_field.region.xy);
    let edge=min(point-cloud_field.region.xy,cloud_field.region.zw-point);
    let width=max(0.001,cloud_field.path_border.w);
    let w=smoothstep(0.0,width,min(edge.x,edge.y));
    var tau=0.0;
    if cloud_field.far.y==1.0 {
        let inv_size=1.0/vec2<f32>(textureDimensions(cloud_optical_depth));
        let outer=vec4<f32>(cloud_field.region.xy,cloud_field.region.z-cloud_field.region.x,0.0);
        tau=atlas_tau_sized(point,outer,vec2<f32>(0.0,1.0),inv_size);
        tau=mix(tau,atlas_tau_sized(point,cloud_field.middle,vec2<f32>(1.0,0.0),inv_size),atlas_weight(point,cloud_field.middle));
        tau=mix(tau,atlas_tau_sized(point,cloud_field.near,vec2<f32>(0.0),inv_size),atlas_weight(point,cloud_field.near));
    }else{
        let depths=textureSampleLevel(cloud_optical_depth,aerial_sampler,saturate(uv),0.0);
        tau=max(0.0,depths.r);
        if profile {
            // Difference cumulative depths on the same ray. Count the
            // fraction of each interval that lies above this receiver.
            let lo=vec4(cloud_field.plane_drift.x,cloud_field.near.xyz);
            let above=saturate((cloud_field.near-world_point.y)/max(vec4(1e-5),cloud_field.near-lo));
            tau=max(0.0,dot(depths-vec4(depths.yzw,0.0),above));
        }
    }
    return mix(exp(-max(0.0,cloud_field.far.x)),exp(-tau),w);
}

// Segment-level evaluation for view-volume integration outside the ground band:
// hoists ceiling rejection, linear cloud-plane projection, and single-tile atlas
// selection once per segment while staying exact at tile and border transitions.
fn cloud_plane_segment(eye:vec3<f32>,direction:vec3<f32>,start:f32,end:f32,count:u32)->f32 {
    let profile=cloud_field.far.z!=0.0;
    let ceiling=select(cloud_field.plane_drift.x,cloud_field.near.w,profile);
    let y0=eye.y+direction.y*start;
    let y1=eye.y+direction.y*end;
    if !cloud_path_supported() || min(y0,y1)>=ceiling { return 1.0; }
    if !profile && cloud_field.far.y==1.0 && max(y0,y1)<ceiling {
        let dir=cloud_field.path_border.xyz;
        let slope=dir.xz/dir.y;
        let p0=eye.xz+direction.xz*start-(y0-ceiling)*slope-cloud_field.plane_drift.yz;
        let p1=eye.xz+direction.xz*end-(y1-ceiling)*slope-cloud_field.plane_drift.yz;
        let seg_min=min(p0,p1);
        let seg_max=max(p0,p1);
        if any(seg_max<=cloud_field.region.xy) || any(seg_min>=cloud_field.region.zw) {
            return exp(-max(0.0,cloud_field.far.x));
        }
        let width=max(0.001,cloud_field.path_border.w);
        let e0=min(p0-cloud_field.region.xy,cloud_field.region.zw-p0);
        let e1=min(p1-cloud_field.region.xy,cloud_field.region.zw-p1);
        if min(min(e0.x,e0.y),min(e1.x,e1.y))>=width {
            let near=cloud_field.near;
            let mid=cloud_field.middle;
            var use_single=false;
            var tile_region=vec4<f32>(0.0);
            var tile_offset=vec2<f32>(0.0);
            if min(atlas_weight(p0,near),atlas_weight(p1,near))>=1.0 {
                use_single=true;
                tile_region=near;
                tile_offset=vec2<f32>(0.0,0.0);
            } else if any(seg_max<=near.xy) || any(seg_min>=near.xy+near.z) {
                if min(atlas_weight(p0,mid),atlas_weight(p1,mid))>=1.0 {
                    use_single=true;
                    tile_region=mid;
                    tile_offset=vec2<f32>(1.0,0.0);
                } else if any(seg_max<=mid.xy) || any(seg_min>=mid.xy+mid.z) {
                    use_single=true;
                    tile_region=vec4<f32>(cloud_field.region.xy,cloud_field.region.z-cloud_field.region.x,0.0);
                    tile_offset=vec2<f32>(0.0,1.0);
                }
            }
            if use_single {
                let inv_size=1.0/vec2<f32>(textureDimensions(cloud_optical_depth));
                let hi_uv=vec2<f32>(1.0)-inv_size;
                let uv0=(p0-tile_region.xy)/tile_region.z;
                let uv1=(p1-tile_region.xy)/tile_region.z;
                let inv_count=1.0/f32(count);
                var visible=0.0;
                for (var sample=0u;sample<count;sample++) {
                    let t=(f32(sample)+0.5)*inv_count;
                    let uv=clamp(mix(uv0,uv1,t),inv_size,hi_uv);
                    let tau=max(0.0,textureSampleLevel(cloud_optical_depth,aerial_sampler,(tile_offset+uv)*0.5,0.0).r);
                    visible+=exp(-tau);
                }
                return visible*inv_count;
            }
        }
    }
    var visible=0.0;
    let inv_count=1.0/f32(count);
    for (var sample=0u;sample<count;sample++) {
        let t=(f32(sample)+0.5)*inv_count;
        visible+=cloud_plane_factor(eye+direction*mix(start,end,t));
    }
    return visible*inv_count;
}
