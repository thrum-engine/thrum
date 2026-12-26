// Where the things that were drawn alone are seen in the scene, and with what mark.
@group(0) @binding(0) var marks_depth: texture_depth_2d;
@group(0) @binding(1) var scene_depth: texture_depth_2d;
struct MarkTold {
    // The colour of the outline, with one for a mark that has one.
    outline: vec4<f32>,
    // How far the scene's pixels were shaken, and the number.
    shaken: vec4<f32>,
}
@group(0) @binding(2) var<uniform> told: MarkTold;

@vertex fn marks_screen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corners = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4(corners[index], 0.0, 1.0);
}

struct MarkSeen {
    @location(0) outline: vec4<f32>,
    @location(1) number: vec4<u32>,
}

fn scene_depth_at(at: vec2<f32>) -> f32 {
    let most = vec2<f32>(textureDimensions(scene_depth)) - 1.0;
    return textureLoad(scene_depth, vec2<i32>(clamp(at + told.shaken.xy, vec2(0.0), most)), 0);
}

@fragment fn marks_seen(@builtin(position) position: vec4<f32>) -> MarkSeen {
    let own = textureLoad(marks_depth, vec2<i32>(position.xy), 0);
    // The scene's pixels stand up to half of one beside these, so a slope is allowed its neighbours.
    let at = position.xy;
    let there = min(scene_depth_at(at), min(
        min(scene_depth_at(at + vec2(1.0, 0.0)), scene_depth_at(at - vec2(1.0, 0.0))),
        min(scene_depth_at(at + vec2(0.0, 1.0)), scene_depth_at(at - vec2(0.0, 1.0)))));
    if own <= 0.0 || own < there * 0.998 { discard; }
    return MarkSeen(told.outline, vec4(u32(told.shaken.z), 0u, 0u, 0u));
}
