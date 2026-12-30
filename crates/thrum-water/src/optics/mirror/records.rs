//! Project the selected mirrors and their histories into the shared GPU layout.
use super::history::History;
use crate::optics::BODY_CAPACITY;
use bytemuck::{Pod, Zeroable};

pub(super) const COUNT: usize = 2;
pub(super) const RECORD_BYTES: u64 =
    size_of::<thrum_render::contribution::SecondaryViewRecord>() as u64;
pub(super) const STATE_BYTES: u64 = size_of::<MirrorInputs>() as u64 + COUNT as u64 * RECORD_BYTES;
pub(super) fn surface_records(buffered: bool) -> String {
    let base = declarations();
    if buffered {
        base + "\nstruct MirrorStorage { state: WaterMirrors, depth: array<f32> }\n"
    } else {
        base + "\nstruct MirrorStorage { state: WaterMirrors }\n"
    }
}

pub(super) fn declarations() -> String {
    format!("const MIRROR_HULL_CAPACITY: u32 = {BODY_CAPACITY}u;\n") + include_str!("records.wgsl")
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct MirrorInputs {
    pub(super) levels: [f32; 4],
    pub(super) hollows: [u32; COUNT],
    pub(super) tolerance: [f32; COUNT],
    pub(super) history: [History; COUNT],
}
