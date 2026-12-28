// How much of a line of so many pixels lies on a point of the picture: where one thing ends before another,
// and where a surface folds. One over the distance runs straight across anything flat, so that a floor seen
// from its edge has no line on it.
fn made_edge(at: vec2<f32>, pixels: f32, size: vec2<f32>) -> f32 {
    // Quantise the centre once. Rounding each displaced UV separately lets the
    // jitter move one neighbour without the other, making a flat floor blink.
    let wide = max(round(pixels * 0.5 * made.drawn.y / size.y), 1.0);
    let at_pixel = floor(made_behind(at) + made.drawn.zw);
    let centre = at_pixel + 0.5 - made.drawn.zw;
    let here = made_depth_at(centre);
    let sides = vec4(
        made_depth_at(centre + vec2(wide, 0.0)),
        made_depth_at(centre - vec2(wide, 0.0)),
        made_depth_at(centre + vec2(0.0, wide)),
        made_depth_at(centre - vec2(0.0, wide)));
    let slant = vec2(wide, -wide);
    let corners = vec4(
        made_depth_at(centre + vec2(wide)),
        made_depth_at(centre - vec2(wide)),
        made_depth_at(centre + slant),
        made_depth_at(centre - slant));
    let nearest = max(here, max(max(max(sides.x, sides.y), max(sides.z, sides.w)),
        max(max(corners.x, corners.y), max(corners.z, corners.w))));
    if nearest <= 0.0 { return 0.0; }
    let bends = max(max(abs(sides.x + sides.y - 2.0 * here), abs(sides.z + sides.w - 2.0 * here)),
        max(abs(corners.x + corners.y - 2.0 * here), abs(corners.z + corners.w - 2.0 * here)));
    // By how much its slope changes there, whatever the distance: a pixel is so much of a metre ahead.
    let pixel = 2.0 * length(made.up.xyz) / made.drawn.y;
    return smoothstep(0.5, 1.1, bends / (nearest * pixel * wide));
}
