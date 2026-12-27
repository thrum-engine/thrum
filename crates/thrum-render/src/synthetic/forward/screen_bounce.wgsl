// The light step reads the last gather's bounce by reprojection,
// checked against depth, exactly as it reads occlusion. After a camera cut or
// a reset it reads no earlier frame and the bounce is zero.
@group(1) @binding(33) var<uniform> bounce_frame: AmbientFrame;
@group(1) @binding(34) var bounce_history: texture_2d<f32>;

fn screen_bounce(input: VertexOutput) -> vec3<f32> {
    if bounce_frame.valid == 0u || input.history_valid == 0u { return vec3(0.0); }
    let previous = input.current_clip + input.clip_delta;
    if previous.w <= 0.0 { return vec3(0.0); }
    let screen = ambient_previous_pixel(input.position.xy, motion_vector(input), bounce_frame);
    let cell = ambient_cell(screen, bounce_frame);
    let lo = cell.low;
    let hi = cell.high;
    let a = textureLoad(bounce_history, lo, 0);
    let b = textureLoad(bounce_history, vec2(hi.x, lo.y), 0);
    let c = textureLoad(bounce_history, vec2(lo.x, hi.y), 0);
    let d = textureLoad(bounce_history, hi, 0);
    let z = previous.z / previous.w;
    let weights = ambient_cell_weights(cell, vec4(a.w, b.w, c.w, d.w), z);
    let weight_sum = weights.x + weights.y + weights.z + weights.w;
    let sum = weights.x * a.rgb + weights.y * b.rgb + weights.z * c.rgb + weights.w * d.rgb;
    if weight_sum <= 1e-4 { return vec3(0.0); }
    return max(sum / weight_sum, vec3(0.0));
}

// Blocked directions answer with the blocker's own light: diffuse only, under
// the material's occlusion, and never part of the occlusion loss.
fn screen_bounce_light(input: VertexOutput, base: vec3<f32>, metalness: f32, ao: f32) -> vec3<f32> {
    return base * (1.0 - metalness) * ao * screen_bounce(input);
}
