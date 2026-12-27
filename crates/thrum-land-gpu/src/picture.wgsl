// The ground in the scene's own picture.
const GROUND_HAS_BLADES: bool = true;

@fragment fn ground_fragment(input: GroundOutput, @builtin(front_facing) front_facing: bool)
    -> OpaqueFragmentOutput {
    let plain = ground_plain(input);
    return opaque_fragment_output(plain, ground_shade(input, plain, front_facing, false));
}

@fragment fn ground_shadowed_fragment(input: GroundOutput, @builtin(front_facing) front_facing: bool)
    -> OpaqueFragmentOutput {
    let plain = ground_plain(input);
    return opaque_fragment_output(plain, ground_shade(input, plain, front_facing, true));
}

@fragment fn ground_fast_fragment(input: GroundOutput, @builtin(front_facing) front_facing: bool)
    -> OpaqueFragmentOutput {
    let plain = ground_plain(input);
    return opaque_fragment_output(plain, ground_shade_fast_entry(input, plain, front_facing, false));
}

@fragment fn ground_fast_shadowed_fragment(input: GroundOutput,
    @builtin(front_facing) front_facing: bool) -> OpaqueFragmentOutput {
    let plain = ground_plain(input);
    return opaque_fragment_output(plain, ground_shade_fast_entry(input, plain, front_facing, true));
}
