// The scene's own shapes under shaded.wgsl: their corners from the scene's vertices, and what is laid on
// them.
@group(3) @binding(5) var<storage, read> shaded_vertices: array<MeshVertex>;

@vertex fn shaded_shape(@builtin(vertex_index) index: u32, @location(7) row: u32) -> ShadedVertex {
    let corner = shaded_vertices[index];
    var output = shaded_vertex(row, corner.a.xyz, corner.a.xyz, vec3(corner.a.w, corner.b.xy), corner.b.zw);
    // Ground goes with the camera, and what is on it stays.
    if live_options(row).z != 0u { output.place = output.world; }
    return output;
}

struct ShadedOwn { material: MaterialRecord, normal: vec3<f32>, }

fn shaded_own(input: ShadedVertex) -> ShadedOwn {
    laid_place = input.mesh_place;
    laid_facing = input.mesh_normal;
    let plain = shaded_plain(input);
    let laid = laid_surface(plain, read_surface_material(plain), normalize(input.normal));
    return ShadedOwn(laid.material, laid.normal);
}
