// The pale glass lights the lantern. A chalky wall has weathered at two scales.
fn shade_surface(sample: SurfaceSample) -> Surface {
    var paint = sample.surface;
    if paint.color.r > 0.95 {
        // Glow is relative to the brightness of white in this view.
        paint.glow = vec3(1.0, 0.62, 0.28) * 0.12;
        return paint;
    }
    let place = sample.world;
    let near = 1.0 - smoothstep(7.0, 13.0, length(place.xz));
    let patches = thrum_noise(place / 0.9) - 0.5;
    let grain = thrum_noise(place / 0.05) + thrum_noise(place / 0.017) - 1.0;
    paint.color *= 1.0 + (0.5 * patches + 0.28 * grain) * near * (1.0 - paint.metal);
    return paint;
}
