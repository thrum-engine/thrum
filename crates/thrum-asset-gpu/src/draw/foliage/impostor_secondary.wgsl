// Secondary-view fragment entries for octahedral impostors (e.g. water basin mirrors).

// Keep depth behind the coverage and clip tests. On Metal, discarding
// after the atlas reads can otherwise leave the billboard's depth behind.
struct ImpostorSecondaryOutput {
    @location(0) colour: vec4<f32>,
    @builtin(sample_mask) coverage: u32,
    @builtin(frag_depth) depth: f32,
}

fn impostor_secondary_output(colour: vec4<f32>, depth: f32) -> ImpostorSecondaryOutput {
    let output = secondary_fragment_output(colour);
    return ImpostorSecondaryOutput(output.colour, output.coverage, depth);
}

@fragment fn impostor_secondary_fragment(input: ImpostorVarying) -> ImpostorSecondaryOutput {
    if plant_dissolved(input.position.xy, unpack2x16unorm(input.view_indices.w)) { discard; }
    let surf = impostor_evaluate(input);
    let cutoff = max(input.phase_flags.z, impostor_table.current_wind.w);
    if surf.coverage < cutoff { discard; }
    let vout = impostor_vertex_output(input, surf);
    if outside_secondary_clip(vout) { discard; }
    let receiver = unshadowed_receiver(vout);
    let colour = shade_impostor(vout, receiver, false, impostor_material(surf.albedo, input.view_weights.w), surf.world_normal);
    return impostor_secondary_output(colour, input.position.z);
}

@fragment fn impostor_secondary_shadowed_fragment(input: ImpostorVarying) -> ImpostorSecondaryOutput {
    if plant_dissolved(input.position.xy, unpack2x16unorm(input.view_indices.w)) { discard; }
    let surf = impostor_evaluate(input);
    let cutoff = max(input.phase_flags.z, impostor_table.current_wind.w);
    if surf.coverage < cutoff { discard; }
    let vout = impostor_vertex_output(input, surf);
    if outside_secondary_clip(vout) { discard; }
    let receiver = forward_shadow_receiver(vout);
    let colour = shade_impostor(vout, receiver, true, impostor_material(surf.albedo, input.view_weights.w), surf.world_normal);
    return impostor_secondary_output(colour, input.position.z);
}
