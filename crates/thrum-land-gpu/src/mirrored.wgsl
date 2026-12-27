// The ground in a view beside the picture, such as the one that a lake reflects. Slopes are taken
// before leaving out what lies past the view's plane, so underwater pixels skip all shading while
// pixels along the clip edge keep valid derivatives.
// Blades are picked for the eye of the picture alone, so none stand here.
const GROUND_HAS_BLADES: bool = false;

@fragment fn ground_mirrored_fragment(input: GroundOutput, @builtin(front_facing) front_facing: bool)
    -> SecondaryOpaqueOutput {
    let plain = ground_plain(input);
    let dx = dpdx(input.world_position);
    let dy = dpdy(input.world_position);
    if outside_secondary_clip(plain) { discard; }
    let colour = ground_shade_fast_with_derivs(input, plain, front_facing, false, dx, dy);
    return secondary_fragment_output(colour);
}

@fragment fn ground_mirrored_shadowed_fragment(input: GroundOutput,
    @builtin(front_facing) front_facing: bool) -> SecondaryOpaqueOutput {
    let plain = ground_plain(input);
    let dx = dpdx(input.world_position);
    let dy = dpdy(input.world_position);
    if outside_secondary_clip(plain) { discard; }
    let colour = ground_shade_fast_with_derivs(input, plain, front_facing, true, dx, dy);
    return secondary_fragment_output(colour);
}
