@group(1) @binding(0) var receiving_depth: texture_depth_2d;

fn film_ground(input: SheetVertex) -> vec3f {
    let depth = textureLoad(receiving_depth, vec2<i32>(input.clip.xy), 0);
    if depth <= 0.0 { return vec3f(1e10); }
    let projected = view.unjittered_view_proj * vec4f(input.world_time.xyz, 1.0);
    let hit = view_aux.inverse_view_proj * vec4f(projected.xy / projected.w,depth,1.0);
    return hit.xyz / hit.w;
}

fn receiving_fade(input: SheetVertex, width: f32) -> f32 {
    let depth = textureLoad(receiving_depth, vec2<i32>(input.clip.xy), 0);
    if depth <= 0.0 { return 1.0; }
    if depth > input.clip.z { return 0.0; }
    // Reconstruct the intersection without the sample's temporal jitter.
    let point = input.world_time.xyz;
    let projected = view.unjittered_view_proj * vec4(point, 1.0);
    let hit = view_aux.inverse_view_proj * vec4(projected.xy / projected.w, depth, 1.0);
    let clearance = length(hit.xyz / hit.w - point);
    return smoothstep(0.0, width, clearance);
}

fn strand_clearance(input: SheetVertex, width: f32, writes_depth: bool) -> f32 {
    if writes_depth {
        let depth = textureLoad(receiving_depth, vec2<i32>(input.clip.xy), 0);
        return select(1.0, 0.0, depth > input.clip.z + 0.00000002);
    }
    return receiving_fade(input, width);
}
