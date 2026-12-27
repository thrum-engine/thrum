@group(2) @binding(40) var<storage, read> caustic_rays: array<vec4<f32>>;
@group(2) @binding(41) var<storage, read_write> prepared_caustic_rays: array<vec4<f32>>;

fn caustic_rest(vertex: u32, scale: u32, spacing: f32) -> vec2<f32> {
    let width = caustic_width(scale);
    let node = vec2(vertex % width, vertex / width);
    return (vec2<f32>(node) - 16.0) * spacing;
}

// The forward ray and its inverse at the water exit use the same
// displaced tangent frame, including the interaction wave.
fn caustic_ray_slope(field: Field, wake: vec4<f32>) -> vec2<f32> {
    let slope = field.slope.xy + wake.yz;
    let du = vec3(1.0 + field.slope.z, slope.x, field.slope.w);
    let dv = vec3(field.slope.w, slope.y, 1.0 + field.velocity.w);
    return water_sun_slope(water_sun_beam(caustic_draw.sun.xyz, normalize(cross(dv, du))));
}

@compute @workgroup_size(64)
fn prepare_caustic_rays(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
) {
    let first = caustic_grid_scale(0u);
    let last = caustic_grid_scale(caustic_draw.quality.y - 1u);
    let index = id.x + id.y * groups.x * 64u + CAUSTIC_RAY_OFFSETS[first];
    if index >= CAUSTIC_RAY_OFFSETS[last + 1u] { return; }
    let scale = u32(index >= CAUSTIC_RAY_OFFSETS[1]) + u32(index >= CAUSTIC_RAY_OFFSETS[2]);
    if caustic_draw.window.w == 0.0 {
        prepared_caustic_rays[index] = vec4(0.0);
        return;
    }
    let spacing = caustic_draw.window.z / f32(512u >> scale);
    let rest = caustic_rest(index - CAUSTIC_RAY_OFFSETS[scale], scale, spacing);
    let point = caustic_draw.window.xy + rest;
    let row = surface_at(point);
    if !row.owned {
        prepared_caustic_rays[index] = vec4(0.0);
        return;
    }
    let field = field_at(point, spacing, row);
    let wake = wake_at(point, 0.0);
    let offset = caustic_ray_slope(field, wake);
    let mean = water_mean_sun_slope(caustic_draw.sun.xyz);
    prepared_caustic_rays[index] = vec4(
        field.displacement.xz + offset * (field.displacement.y + wake.x),
        offset - mean,
    );
}
