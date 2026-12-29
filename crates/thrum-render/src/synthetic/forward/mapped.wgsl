fn sun_visibility(_input: VertexOutput, receiver: ShadowReceiver) -> f32 {
    return mapped_sun_visibility(view.camera_xyz_time.xyz, receiver);
}
// Whether the search works out slopes of its own, so that every pixel of a quad has to enter it.
const SUN_SEARCH_HAS_SLOPES: bool = false;

// A mapped receiver needs no extra varying.
fn scene_vertex(plain: VertexOutput, model: mat4x4f, local: vec3f) -> VertexOutput {
    return plain;
}
fn shadow_position(input: VertexOutput) -> vec3f {
    return input.world_position;
}
