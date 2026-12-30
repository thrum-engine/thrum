//! Water samples and the GPU cell labels derived from them.
use bytemuck::{Pod, Zeroable};

pub(in crate::interaction) const DRY: u32 = u32::MAX;
pub(in crate::interaction) const REST: u32 = u32::MAX;
pub(in crate::interaction) const DEPTHS: [&[f32]; 3] = [
    &[0.25, 0.5, 1.0, 2.0, 4.0, 8.0],
    &[1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0],
    &[0.005, 0.01, 0.02, 0.04, 0.08, 0.16, 0.32],
];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(in crate::interaction) struct Cell {
    pub region: u32,
    pub low: u32,
    pub high: u32,
    pub blend: f32,
    pub shore_loss: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Wet {
    pub(super) body: usize,
    pub(super) component: Option<u32>,
    pub(super) depth: f32,
    pub(super) level: f64,
    pub(super) current: [f64; 2],
}
