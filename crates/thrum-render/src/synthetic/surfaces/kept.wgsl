// made.w, low to high: two octahedral coordinates (8 each), the lamp bit,
// weather class (3), metal (5), openness (5), model and reactive (1 each).
// A pole at byte 127 represents an axis exactly, including flat ground.
fn shaded_pack(facing: vec2<f32>, flags: u32) -> u32 {
    let both = vec2<u32>(round(clamp(facing, vec2(-1.0), vec2(1.0)) * 127.0 + 127.0));
    return both.x | (both.y << 8u) | ((flags & 2u) << 15u) | ((flags & 0x70u) << 13u);
}

fn shaded_flags(word: u32) -> u32 {
    return ((word >> 15u) & 2u) | ((word >> 13u) & 0x70u);
}

fn shaded_facing(word: u32) -> vec2<f32> {
    return vec2<f32>(vec2(word, word >> 8u) & vec2(255u)) / 127.0 - 1.0;
}

fn shaded_octahedral(direction: vec3<f32>) -> vec2<f32> {
    let size = abs(direction.x) + abs(direction.y) + abs(direction.z);
    // A direction of no length, or of none that is a number, faces up.
    if !(size > 1e-20) || size > 1e30 { return vec2(0.0, 1.0); }
    let flat = direction / size;
    let folded = (1.0 - abs(flat.yx)) * select(vec2(-1.0), vec2(1.0), flat.xy >= vec2(0.0));
    return select(folded, flat.xy, flat.z >= 0.0);
}

fn shaded_direction(packed: vec2<f32>) -> vec3<f32> {
    let rest = vec3(packed, 1.0 - abs(packed.x) - abs(packed.y));
    let under = max(-rest.z, 0.0);
    return normalize(vec3(rest.xy + select(vec2(under), vec2(-under), rest.xy >= vec2(0.0)), rest.z));
}
