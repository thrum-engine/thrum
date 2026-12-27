struct CloudField {
    region: vec4<f32>, // min XZ, max XZ in the advected field coordinates
    plane_drift: vec4<f32>, // plane Y, displacement XZ, lowest valid Sun sine
    validity: vec4<f32>,
}

fn cloud_path_supported() -> bool {
    return cloud_field.validity.x != 0.0 && cloud_sun_direction().y >= cloud_field.plane_drift.w;
}

// One factor for every direct-Sun path. Field values already describe optical
// depth along the true Sun ray, so no second obliquity correction is applied.
fn cloud_plane_factor(world_point: vec3<f32>) -> f32 {
    let sun=cloud_sun_direction();
    if !cloud_path_supported() || world_point.y>=cloud_field.plane_drift.x { return 1.0; }
    let distance=(cloud_field.plane_drift.x-world_point.y)/sun.y;
    let point=world_point.xz+sun.xz*distance-cloud_field.plane_drift.yz;
    if any(point<cloud_field.region.xy) || any(point>cloud_field.region.zw) { return 1.0; }
    let uv=(point-cloud_field.region.xy)/(cloud_field.region.zw-cloud_field.region.xy);
    let tau=max(0.0,textureSampleLevel(cloud_optical_depth,aerial_sampler,uv,0.0).r);
    return exp(-tau);
}

fn cloud_plane_segment(eye: vec3<f32>, direction: vec3<f32>, start: f32, end: f32, count: u32) -> f32 {
    if !cloud_path_supported()
        || min(eye.y + direction.y * start, eye.y + direction.y * end) >= cloud_field.plane_drift.x {
        return 1.0;
    }
    var visible = 0.0;
    let inv_count = 1.0 / f32(count);
    for (var sample = 0u; sample < count; sample++) {
        let t = (f32(sample) + 0.5) * inv_count;
        visible += cloud_plane_factor(eye + direction * mix(start, end, t));
    }
    return visible * inv_count;
}
