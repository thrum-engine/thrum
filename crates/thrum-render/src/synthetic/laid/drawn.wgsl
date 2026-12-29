// The scene's own draws of surfaces made by rule. The corners say where they are in their mesh, too.
struct LaidVertexOutput {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) material: u32,
    @location(2) normal: vec3<f32>,
    @location(3) world_position: vec3<f32>,
    @location(4) clip_delta: vec4<f32>,
    @location(5) @interpolate(flat) history_valid: u32,
    @location(6) current_clip: vec4<f32>,
    @location(8) @interpolate(flat) plant_cover: vec2<f32>,
    @location(9) place: vec3<f32>,
    @location(10) facing: vec3<f32>,
}

fn laid_vertex_at(vertex_index: u32, slot: u32) -> LaidVertexOutput {
    let plain = vertex_at(vertex_index, slot);
    let vertex = mesh_vertices[vertex_index];
    return LaidVertexOutput(plain.position, plain.uv, plain.material, plain.normal, plain.world_position,
        plain.clip_delta, plain.history_valid, plain.current_clip, plain.plant_cover,
        vertex.a.xyz, vec3(vertex.a.w, vertex.b.xy));
}

@vertex fn laid_vertex(@builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32) -> LaidVertexOutput {
    return laid_vertex_at(vertex_index, instance_index);
}

@vertex fn laid_compacted_vertex(@builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) instance_index: u32) -> LaidVertexOutput {
    return laid_vertex_at(vertex_index, visible[instance_index]);
}

fn laid_shade(input: VertexOutput, receiver: ShadowReceiver, front_facing: bool, shadowed: bool) -> vec4<f32> {
    if scene_plant_dissolve && plant_dissolved(input.position.xy, input.plant_cover) { discard; }
    let laid = laid_surface(input, read_surface_material(input), normalize(input.normal));
    // No row of the table has pictures of its own here: the arrays hold the grains.
    let shaded = shade_texels(input, receiver, front_facing, shadowed, laid.material, laid.normal,
        vec4(1.0), vec4(1.0), vec4(1.0));
    return display_in_world(input.uv, laid.material, shaded);
}
