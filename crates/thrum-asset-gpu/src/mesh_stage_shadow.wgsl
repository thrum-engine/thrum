var<workgroup> shadow_survivor_count: atomic<u32>;

@task @payload(cooked_payload) @workgroup_size(32)
fn shadow_object(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) -> @builtin(mesh_task_size) vec3<u32> {
    if lane == 0u {
        atomicStore(&shadow_survivor_count, 0u);
    }
    workgroupBarrier();
    let begin = group.x * 64u;
    let end = begin + min(64u, mesh_placement.draw.y - begin);
    let scale = bitcast<f32>(mesh_placement.draw.w);
    for (var i = begin + lane; i < end; i += 32u) {
        var rejection = 0u;
        if mesh_placement.draw.z != 0u {
            rejection = meshlet_frustum_rejection(mesh_bounds[i], mesh_placement.model, light_view_projection, scale);
        }
        cooked_report_rejection(rejection);
        if rejection == 0u {
            let slot = atomicAdd(&shadow_survivor_count, 1u);
            cooked_payload.survivors[slot] = i;
        }
    }
    workgroupBarrier();
    return vec3(atomicLoad(&shadow_survivor_count), 1u, 1u);
}

struct ShadowVertex { @builtin(position) position: vec4<f32> }
struct ShadowOutput {
    @builtin(vertices) vertices: array<ShadowVertex, 64>,
    @builtin(primitives) primitives: array<CookedPrimitive, 124>,
    @builtin(vertex_count) vertex_count: u32,
    @builtin(primitive_count) primitive_count: u32,
}
var<workgroup> shadow_output: ShadowOutput;

@mesh(shadow_output) @payload(cooked_payload) @workgroup_size(32)
fn shadow_mesh(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let meshlet = mesh_table[cooked_payload.survivors[group.x]];
    if lane == 0u {
        shadow_output.vertex_count = meshlet.vertex_count;
        shadow_output.primitive_count = meshlet.triangle_count;
    }
    for (var i = lane; i < meshlet.vertex_count; i += 32u) {
        let vertex = cooked_meshlet_vertices[meshlet.vertex_offset + i] * 3u;
        if IGNORE_PLACEMENT {
            shadow_output.vertices[i].position = light_view_projection * vec4<f32>(mesh_position(vertex), 1.0);
        } else {
            shadow_output.vertices[i].position = caster_position(mesh_position(vertex), mesh_placement.model);
        }
    }
    for (var i = lane; i < meshlet.triangle_count; i += 32u) {
        shadow_output.primitives[i].indices = mesh_triangle(meshlet.triangle_offset + i * 3u);
    }
}
