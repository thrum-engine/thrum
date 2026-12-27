    @location(3) current:vec4<f32>, @location(4) previous:vec4<f32>,
    @location(5) @interpolate(flat) body:u32,
    @location(6) surf_weight:f32,
    @location(7) surf_normal_variance:vec4<f32>,
    @location(8) breaking_face_weight:f32,
    @location(9) crest_map:vec3<f32>,
    @location(10) crest_slope:vec2<f32>,
    @location(11) before_lens:vec3<f32>,
    @location(12) rest_tangent_x:vec3<f32>,
    @location(13) rest_tangent_z:vec3<f32>,
    @location(14) exit_plane:vec4<f32>,
}

// Leave room above a shallow bed at the trough. At a tidal join both
// sheets must agree on the full displacement, including horizontal drift.
fn inland_trough(height: f32, depth: f32, weight: f32) -> f32 {
    let room = 0.5 * (depth - min(depth * 0.42, 0.14));
    let excess = -height - room;
    if excess <= 0. { return height; }
    let bounded = -(room + (excess * room) / (excess + room + 1e-5));
    return mix(height, bounded, weight * (1. - smoothstep(1.2, 2., depth)));
}

fn inland_displacement(d: vec3f, depth: f32, weight: f32) -> vec3f {
    let horizontal = mix(1., smoothstep(0.02, 0.35, depth), weight);
    return vec3(d.x * horizontal, inland_trough(d.y, depth, weight), d.z * horizontal);
}

fn displaced_water_vertex(vertex: vec4<f32>, index: u32, track_history: bool) -> VertexOut {
    let sea=vertex.w==0.0;
    let body=u32(vertex.w);
    let anchor=select(vec2(0.0),floor(view.camera_xyz_time.xz),sea);
    var rest=anchor+vertex.xy;
