// The finished picture in a game's own hands, after display/lens.wgsl: a function of the game's over every
// pixel, then a grade, then an outline round what the game marks, and last the lens's film.
struct MadePicture {
    // This screen's clock and the scene's, how wide an outline is in pixels, and how far away nothing is.
    clocks: vec4<f32>,
    // Where the camera is, and how far its near plane.
    eye: vec4<f32>,
    // The ray through the middle of the picture, and what a unit to the right and up adds to it, for each
    // metre ahead.
    ahead: vec4<f32>,
    across: vec4<f32>,
    up: vec4<f32>,
    // The size of the scene as it was drawn, and how far its pixels were shaken.
    drawn: vec4<f32>,
    // The grade: its warmth, saturation and contrast, then whether anything has a mark, then the colours of
    // shadows and of highlights.
    grade: vec4<f32>,
    shadows: vec4<f32>,
    highlights: vec4<f32>,
}
@group(0) @binding(8) var made_depth: texture_depth_2d;
@group(0) @binding(9) var made_outline: texture_2d<f32>;
@group(0) @binding(10) var made_marks: texture_2d<u32>;
@group(0) @binding(11) var<uniform> made: MadePicture;

// Light past white that the display can show, or zero for one with no more than white.
var<private> made_headroom: f32;

// The place in the scene as it was drawn, in its pixels, that a point of the picture shows.
fn made_behind(at: vec2<f32>) -> vec2<f32> {
    let size = vec2<f32>(textureDimensions(scene));
    return (lens_bent(at * size - size * 0.5, size) / size + 0.5) * made.drawn.xy;
}

fn made_depth_at(behind: vec2<f32>) -> f32 {
    let pixel = clamp(behind + made.drawn.zw, vec2(0.0), made.drawn.xy - 1.0);
    return textureLoad(made_depth, vec2<i32>(pixel), 0);
}

fn made_metres(depth: f32) -> f32 {
    return made.eye.w / max(depth, made.eye.w / made.clocks.w);
}

// Metres ahead of the camera to what a point of the picture shows.
fn thrum_depth(at: vec2<f32>) -> f32 {
    return made_metres(made_depth_at(made_behind(at)));
}

// The number that the game tagged what a point of the picture shows with, or none.
fn thrum_tag(at: vec2<f32>) -> u32 {
    let pixel = vec2<i32>(clamp(made_behind(at), vec2(0.0), made.drawn.xy - 1.0));
    return select(0u, textureLoad(made_marks, min(pixel, vec2<i32>(textureDimensions(made_marks)) - 1), 0).r,
        made.grade.w > 0.0);
}

// The finished colour of another point of the picture.
fn thrum_picture(at: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(scene));
    let place = clamp(at * size, vec2(0.5), size - 0.5);
    return displayed(picture_scene(place, vec2<i32>(place)), made_headroom);
}

// How much of a line of so many pixels lies on a point of the picture: where one thing ends before another,
// and where a surface folds. One over the distance runs straight across anything flat, so that a floor seen
// from its edge has no line on it.
fn thrum_edge(at: vec2<f32>, pixels: f32) -> f32 {
    let size = vec2<f32>(textureDimensions(scene));
    let wide = max(pixels, 0.5) * 0.5;
    let half_size = wide / size;
    let here = made_depth_at(made_behind(at));
    let sides = vec4(
        made_depth_at(made_behind(at + vec2(half_size.x, 0.0))),
        made_depth_at(made_behind(at - vec2(half_size.x, 0.0))),
        made_depth_at(made_behind(at + vec2(0.0, half_size.y))),
        made_depth_at(made_behind(at - vec2(0.0, half_size.y))));
    let slant = half_size * 0.7;
    let corners = vec4(
        made_depth_at(made_behind(at + slant)),
        made_depth_at(made_behind(at - slant)),
        made_depth_at(made_behind(at + vec2(slant.x, -slant.y))),
        made_depth_at(made_behind(at + vec2(-slant.x, slant.y))));
    let nearest = max(here, max(max(max(sides.x, sides.y), max(sides.z, sides.w)),
        max(max(corners.x, corners.y), max(corners.z, corners.w))));
    if nearest <= 0.0 { return 0.0; }
    let bends = max(max(abs(sides.x + sides.y - 2.0 * here), abs(sides.z + sides.w - 2.0 * here)),
        max(abs(corners.x + corners.y - 2.0 * here), abs(corners.z + corners.w - 2.0 * here)));
    // By how much its slope changes there, whatever the distance: a pixel is so much of a metre ahead.
    let pixel = 2.0 * length(made.up.xyz) / size.y;
    return smoothstep(0.5, 1.1, bends / (nearest * pixel * wide));
}

fn made_graded(colour: vec3<f32>) -> vec3<f32> {
    // Warm light has more red and less blue at the same brightness.
    let warm = exp2(vec3(0.5, 0.0, -0.7) * made.grade.x);
    var graded = colour * warm / dot(warm, REC709_LUMA);
    let light = max(dot(graded, REC709_LUMA), 0.0);
    // Contrast turns about middle grey and leaves a colour its hue.
    if light > 0.0 { graded *= pow(light / 0.18, made.grade.z - 1.0); }
    let level = max(dot(graded, REC709_LUMA), 0.0);
    graded = max(mix(vec3(level), graded, made.grade.y), vec3(0.0));
    return graded * mix(made.shadows.rgb, made.highlights.rgb, smoothstep(0.0, 1.0, sqrt(level)));
}

// The outline: the colour of the mark nearest to a point beside it, over a point that has none itself.
fn made_outlined(colour: vec3<f32>, at: vec2<f32>) -> vec3<f32> {
    // The scene may fill a part of its images, and an outline is as wide on the picture.
    let extent = vec2<f32>(textureDimensions(made_outline));
    let size = vec2<f32>(textureDimensions(scene));
    let uv = made_behind(at / size) / extent;
    let inside = textureSampleLevel(made_outline, lens_filter, uv, 0.0).a;
    let reach = made.clocks.z / size * made.drawn.xy / extent;
    var sum = vec4(0.0);
    var most = 0.0;
    for (var turn = 0; turn < 16; turn++) {
        let angle = f32(turn) * 0.39269908;
        let way = vec2(cos(angle), sin(angle)) * reach;
        for (var step = 1; step <= 2; step++) {
            let mark = textureSampleLevel(made_outline, lens_filter, uv + way * f32(step) * 0.5, 0.0);
            sum += mark;
            most = max(most, mark.a);
        }
    }
    if most <= 0.0 { return colour; }
    return mix(colour, sum.rgb / max(sum.a, 1e-4), most * (1.0 - inside));
}

fn picture_film(colour: vec3<f32>, at: vec2<f32>, headroom: f32) -> vec3<f32> {
    made_headroom = headroom;
    let limit = vec3(max(headroom, 1.0));
    var finished = colour;
    if MADE_BY_THE_GAME { finished = clamp(made_by_the_game(colour, at), vec3(0.0), limit); }
    finished = clamp(made_graded(finished), vec3(0.0), limit);
    if made.clocks.z > 0.0 { finished = made_outlined(finished, at); }
    return lens_film(finished, at, headroom);
}
