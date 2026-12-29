// Height in metres chooses a painted band, the gallery, the lantern or the roof.
fn shade_surface(sample: SurfaceSample) -> Surface {
    var paint = sample.surface;
    let y = sample.world.y;
    if y < 12.0 {
        let band = smoothstep(0.45, 0.55, abs(fract(y / 4.0) - 0.5) * 2.0);
        paint.color = mix(vec3(0.85, 0.84, 0.80), vec3(0.55, 0.04, 0.03), band);
        paint.roughness = 0.55;
    } else if y < 12.3 {
        paint.color = vec3(0.05);
        paint.metal = 0.9;
        paint.roughness = 0.4;
    } else if y < 13.9 {
        paint.color = vec3(0.9, 0.8, 0.5);
        paint.glow = vec3(1.0, 0.75, 0.333) * 0.24;
        paint.roughness = 0.1;
    } else {
        paint.color = vec3(0.25, 0.04, 0.03);
        paint.metal = 0.6;
        paint.roughness = 0.35;
    }
    return paint;
}
