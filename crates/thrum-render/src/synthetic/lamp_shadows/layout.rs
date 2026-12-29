//! Storage and dispatch geometry shared by the drawn and traced lamp maps.

/// Texels along a map's side, its gutter included.
pub(super) const SIDE: u32 = 512;
/// The shader's workgroup side.
const GROUP: u32 = 8;
/// Names the images and buffers the maps keep between pictures.
pub(super) const TRACED_OWNER: u64 = 0x4c4d_0001;
pub(super) const FACES_OWNER: u64 = 0x4c4d_0002;
pub(super) const DRAWN_OWNER: u64 = 0x4c4d_0003;

/// The number of the map that a lamp of a refresh has.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the lane holds the number of a map"
)]
pub(super) fn map_of(lamp: &[[f32; 4]; 5]) -> usize {
    lamp[1][3] as usize
}

pub(super) fn dispatch(pass: &mut wgpu::ComputePass<'_>, count: u32) {
    // When no lamp needs a map, one group that finds no work still gives the pass its time.
    let side = if count == 0 { 1 } else { SIDE / GROUP };
    pass.dispatch_workgroups(side, side, count.max(1));
}
