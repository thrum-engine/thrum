fn gravel_hash(point: vec2<f32>) -> f32 {
    let q = fract(vec3(point.xyx) * vec3(0.1031, 0.11369, 0.13787));
    let p = q + dot(q, q.yzx + 19.19);
    return fract((p.x + p.y) * p.z);
}

fn ground_noise(point: vec2<f32>) -> f32 {
    let i = floor(point);
    let f = smoothstep(vec2(0.0), vec2(1.0), fract(point));
    let n = mix(
        mix(gravel_hash(i), gravel_hash(i + vec2(1.0, 0.0)), f.x),
        mix(gravel_hash(i + vec2(0.0, 1.0)), gravel_hash(i + vec2(1.0, 1.0)), f.x),
        f.y,
    );
    // Below the pixel footprint the texture tends to its mean.
    return mix(n, 0.5, smoothstep(0.3, 1.7, max(length(dpdx(point)), length(dpdy(point)))));
}


fn lake_gravel(p: vec2<f32>, pixel: f32, amount: f32, silt: vec3<f32>) -> vec3<f32> {
    let edge = smoothstep(0.13, 0.63, pixel);
    if edge >= 1.0 { return silt; }
    let i = floor(p);
    let seed = gravel_hash(i);
    let roll = gravel_hash(i + vec2(311., 7.));
    let offset = vec2(gravel_hash(i + vec2(46., 95.)), roll) - 0.5;
    let size = 0.12 + 0.23 * seed;
    let d = fract(p) - 0.5 - offset * (0.95 - 2. * size);
    let axis = vec2(cos(16. * roll), sin(16. * roll));
    let q = vec2(dot(d, axis), dot(d, vec2(axis.y, -axis.x)) * (1.1 + 0.8 * roll));
    let r = length(q) + 0.081 * sin(q.y * 17.) * q.x + 0.055 * q.y * sin(q.x * 26.);
    let fade = max(0.012, 0.55 * pixel);
    let weight = (1. - edge) * smoothstep(0., 0.19, seed + amount - 1.02);
    let cover = 1. - smoothstep(size - fade, size + fade, r);
    let grain = gravel_hash(i + vec2(76., 24.));
    let gravel = mix(vec3(0.067, 0.059, 0.052), vec3(0.46, 0.42, 0.34), grain);
    let rim = 1. - smoothstep(size, size + fade + 0.04, r);
    return mix(silt * (1. - 0.28 * weight * rim), gravel * (1. - 0.43 * r / size), weight * cover);
}

fn lake_bottom(xz: vec2<f32>, pixel: f32, cover: f32, coarse: f32, fine: f32) -> vec3<f32> {
    // Beds of pale sand alternate with exposed gravel. Both sets of
    // stones keep their size in metres as the eye moves below water.
    let shoal = smoothstep(0.27, 0.73, 0.6 * cover + 0.4 * coarse);
    let ridge = dot(xz, vec2(13.9, -5.2)) + 10. * cover + 2. * coarse
        + 2.7 * sin(dot(xz, vec2(1.33, 1.36)) + 4. * cover);
    let corrugation = sin(ridge) + 0.35 * sin(2. * ridge + 0.7);
    let silt = mix(vec3(0.52, 0.45, 0.31), vec3(0.25, 0.22, 0.176), shoal)
        * (0.72 + 0.25 * coarse + 0.31 * fine + 0.085 * corrugation * (1. - shoal) * (1. - smoothstep(.06, .23, pixel)));
    let exposure = smoothstep(0.32, 0.7, 0.58 * coarse + 0.42 * cover);
    let bank = lake_gravel(xz * 4.5 + coarse * 0.29, 4.5 * pixel, 0.47 * exposure, silt);
    let rotated = vec2(dot(xz, vec2(0.8, 0.6)), dot(xz, vec2(0.6, -0.8)));
    return lake_gravel(rotated * 14. + 0.46 * coarse, 14. * pixel, 0.12 + 0.59 * exposure, bank);
}

fn cooked_surface(surface: CookedSurface, at: CookedSurfacePoint) -> CookedSurface {
    let xz = at.world.xz;
    let height = at.world.y - ISLAND_DATUM;
    let low = ground_noise(xz * 0.07);
    let cover = ground_noise(xz * 0.31 + vec2(low * 2.0)) * 0.5 + low * 0.5;
    let coarse = ground_noise(xz * vec2(2.7, 3.2));
    let fine = ground_noise(xz * 32.0);
    let ripples = sin(xz.x * 24.0 + 7.0 * low + ground_noise(xz * 1.8));
    let pixel = length(fwidth(xz));
    let ripple_fade = 1.0 - smoothstep(0.014, 0.12, pixel);
    // Fragment derivatives above need uniform control flow across the quad.
    if any(surface.base_colour.rgb < vec3(0.99)) { return surface; }
    var out = surface;
    let beach = vec3(0.43, 0.34, 0.20) * (0.75 + 0.24 * cover + 0.2 * coarse + 0.22 * fine + 0.05 * ripples * ripple_fade);
    let grass = mix(vec3(0.063, 0.105, 0.029), vec3(0.21, 0.22, 0.082), smoothstep(0.11, 0.84, cover))
        * (0.79 + 0.34 * coarse + 0.20 * fine);
    let stone = vec3(0.31, 0.25, 0.18) * (0.62 + 0.27 * cover + 0.29 * coarse + 0.23 * fine);
    let lake = 8.2 + 0.12 * length((xz - vec2(183.0, 5.0)) * vec2(1.0, 1.16));
    let pond = 8.0 + 0.24 * length((xz - vec2(104.0, 93.0)) * vec2(1.0, 1.13));
    let gravel = 1.0 - smoothstep(0.35, 1.55 + coarse * 0.7, abs(height - select(10.6, 12.0, lake < pond)));
    let upland = smoothstep(18.0, 33.0, height + 10.0 * cover);
    let terrain = mix(beach, mix(grass, stone, max(gravel * 0.85, upland)),
        smoothstep(1.3, 4.8, height + 1.3 * cover));
    // The sheltered pond's silt floor reflects the narrow light ridges.
    // Blend it into the grassy bank across the surveyed pond's shoreline.
    let pond_floor = (1.0 - smoothstep(10.4, 10.9, height))
        * (1.0 - smoothstep(14.0, 20.0, length((xz - vec2(104.0, 93.0)) * vec2(1.0, 1.13))));
    let silt = mix(beach, vec3(0.64, 0.56, 0.41), 0.65);
    out.base_colour = vec4(mix(terrain, silt, pond_floor), 1.0);
    out.roughness = 0.9;
    let lake_floor = (1. - smoothstep(11.62, 12.22, height + 0.15 * coarse))
        * (1. - smoothstep(12., 12.43, lake));
    if lake_floor > 0. {
        let sand = lake_bottom(xz, pixel, cover, coarse, fine);
        out.base_colour = vec4(mix(out.base_colour.rgb, sand, lake_floor), 1.);
    }
    if SPRING_CUT {
        // The channel was scoured into the hillside as far as the
        // spring, long before this year's flow. Its exposed gravel
        // continues under water. Moss returns on the higher shelves.
        let centre = 180.0 + 1.1 * sin((xz.y + 32.0) / 8.0);
        let width = abs(xz.x - centre);
        let channel = smoothstep(-115.0, -97.0, xz.y) * (1.0 - smoothstep(-20.0, -12.0, xz.y))
            * (1.0 - smoothstep(13.0, 27.0, width));
        let shelf = smoothstep(4.5, 6.7, width + 1.6 * (cover - 0.53) + 0.46 * (fine - 0.5));
        let ledge = 1.0 - smoothstep(0.53, 0.87, at.normal.y + (cover - 0.5) * 0.76);
        let gravel_bed = mix(vec3(0.031, 0.039, 0.032), vec3(0.132, 0.112, 0.091), cover)
            * (0.25 + 0.84 * coarse + 0.71 * fine);
        let moss = mix(vec3(0.012, 0.036, 0.015), vec3(0.094, 0.132, 0.028), smoothstep(0.27, 0.70, cover))
            * (0.39 + 0.87 * coarse + 0.37 * fine);
        let basalt = vec3(0.064, 0.068, 0.071) * (0.40 + 0.53 * cover + 0.59 * coarse + 0.23 * fine);
        let cut = mix(gravel_bed, mix(moss, basalt, ledge), shelf);
        out.base_colour = vec4(mix(out.base_colour.rgb, cut, channel), 1.0);
    }
    return out;
}
