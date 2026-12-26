// The light on surfaces that a game's own shaders made, after a forward shader. Their pass kept what each
// pixel is made of and how it moves; this lights it as any other surface.
// What a glow of 1 is worth, of the scene's own shapes and of models in the luminance shown as white. Then
// how much nearer than it was found a surface is lit.
struct ShadedLight { glow: vec4<f32>, }
@group(2) @binding(0) var made_of: texture_2d<u32>;
@group(2) @binding(1) var made_motion: texture_2d<f32>;
@group(2) @binding(2) var made_depth: texture_depth_2d;
@group(2) @binding(3) var<uniform> shaded_light: ShadedLight;

struct ShadedLit {
    @location(0) colour: vec4<f32>,
    @location(1) motion: vec2<f32>,
    @location(2) reactive: f32,
    @builtin(frag_depth) depth: f32,
}

@vertex fn shaded_screen(@builtin(vertex_index) corner: u32) -> @builtin(position) vec4<f32> {
    return vec4(f32(corner & 1u) * 4.0 - 1.0, f32(corner >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn shaded_place(pixel: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(pixel) + 0.5) * view_aux.viewport_inv_viewport.zw;
    let at = view_aux.inverse_view_proj * vec4(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), max(depth, 1e-9), 1.0);
    return at.xyz / max(at.w, 1e-7);
}

fn shaded_direction(packed: vec2<f32>) -> vec3<f32> {
    let rest = vec3(packed, 1.0 - abs(packed.x) - abs(packed.y));
    let under = max(-rest.z, 0.0);
    return normalize(vec3(rest.xy + select(vec2(under), vec2(-under), rest.xy >= vec2(0.0)), rest.z));
}

// The step to a neighbour pixel on the plane of a surface at `at` that faces `facing`.
fn shaded_step(at: vec3<f32>, facing: vec3<f32>, pixel: vec2<i32>) -> vec3<f32> {
    let eye = view.camera_xyz_time.xyz;
    let ray = shaded_place(pixel, 0.5) - eye;
    let falls = dot(ray, facing);
    let far = dot(at - eye, facing) / select(falls, 1e-4, abs(falls) < 1e-4);
    let step = eye + ray * far - at;
    // A plane seen from its side meets the next pixel's ray anywhere.
    let most = 0.1 * length(at - eye);
    let long = length(step);
    return step * min(1.0, most / max(long, 1e-6));
}

@fragment fn shaded_lit(@builtin(position) pixel: vec4<f32>) -> ShadedLit {
    let on = vec2<i32>(pixel.xy);
    let depth = textureLoad(made_depth, on, 0);
    if depth == 0.0 { discard; }
    let made = textureLoad(made_of, on, 0);
    let motion = textureLoad(made_motion, on, 0).xy;
    let at = shaded_place(on, depth);
    let facing = shaded_direction(vec2<f32>(vec2(made.w, made.w >> 10u) & vec2(1023u)) / 511.0 - 1.0);
    let normal = shaded_direction(unpack2x16snorm(made.y));

    var input: VertexOutput;
    input.position = vec4(pixel.xy, depth, 1.0);
    input.world_position = at;
    input.normal = facing;
    input.current_clip = view.unjittered_view_proj * vec4(at, 1.0);
    // Where it stood in the last picture, on the screen. How far off it was is taken from the camera.
    let known = motion.x < MAX_FINITE_HALF * 0.5;
    let before = view.previous_view_proj * vec4(at, 1.0);
    let screen = input.current_clip.xy / input.current_clip.w
        + motion / (vec2(0.5, -0.5) * view_aux.viewport_inv_viewport.xy);
    input.history_valid = select(0u, 1u, known && before.w > 0.0);
    input.clip_delta = select(vec4(0.0), vec4(screen * before.w, before.zw) - input.current_clip, known);

    var material: MaterialRecord;
    let colour = unpack4x8unorm(made.x);
    material.base = vec4(colour.rgb * colour.rgb, 1.0);
    let exponent = exp2(f32(made.z >> 27u) - 24.0);
    let glow = vec3<f32>(vec3(made.z, made.z >> 9u, made.z >> 18u) & vec3(511u)) * exponent;
    let of_model = scene_exposure.y * shaded_light.glow.y;
    let worth = select(shaded_light.glow.x, of_model, (made.w & 0x40000000u) != 0u);
    material.emissive_cutoff = vec4(glow * worth, 0.0);
    material.surface = vec4(f32((made.w >> 25u) & 31u) / 31.0, colour.a, f32((made.w >> 20u) & 31u) / 31.0, 1.0);
    material.transmission = vec4(1.0, 1.0, 1.0, 0.0);

    let receiver = ShadowReceiver(at, shaded_step(at, facing, on + vec2(1, 0)),
        shaded_step(at, facing, on + vec2(0, 1)), facing);
    let lit = shade_texels(input, receiver, true, SHADED_IN_SHADOW, material, normal,
        vec4(1.0), vec4(1.0), vec4(1.0));
    return ShadedLit(lit, motion, select(1.0, SHADED_REACTIVE * f32(made.w >> 31u), known),
        min(depth * shaded_light.glow.z, 1.0));
}
