//! Physical display inputs and the extra bindings a picture shader reads.

use crate::binding;
use crate::records::MadePicture;
use crate::synthetic::camera_bloom::Glow;

pub(super) const PICTURE_BYTES: u64 = size_of::<MadePicture>() as u64;
pub(super) const VALUES_BYTES: u64 = size_of::<crate::hook::Block>() as u64;

/// Physical views for one admitted pre-tone choice, prepared before readiness.
/// The graph IDs in `PreToneInput` must name these exact resources. Both exposure
/// sides follow the forward/history write side; retained/skipped inputs must
/// retain their matching exposure rather than borrow a newer sample.
#[derive(Clone, Copy)]
pub(crate) struct PreToneViews<'a> {
    /// Colour on the declared source grid.
    pub colour: &'a wgpu::TextureView,
    /// Motion on the scene render grid.
    pub motion: &'a wgpu::TextureView,
    /// Resolved exposure buffers, selected by the submitted frame's write side.
    pub exposure: &'a [wgpu::Buffer; 2],
    /// The glow, for a stage that was prepared with one.
    pub glow: Option<Glow<'a>>,
    /// The scene behind the picture, for a stage that the game has a hand in.
    pub made: Option<MadeViews<'a>>,
}

/// What such a display reads beside what the lens reads, in the order of its bindings.
#[derive(Clone, Copy)]
pub(crate) struct MadeViews<'a> {
    /// How far away everything is, on the scene's grid.
    pub(crate) depth: &'a wgpu::TextureView,
    /// The colours of the marks, and their numbers.
    pub(crate) marks: Option<[&'a wgpu::TextureView; 2]>,
}

pub(super) fn picture_layout() -> [wgpu::BindGroupLayoutEntry; 5] {
    let fragment = wgpu::ShaderStages::FRAGMENT;
    let flat = wgpu::TextureViewDimension::D2;
    let colour = wgpu::TextureSampleType::Float { filterable: true };
    [
        binding::texture(8, fragment, wgpu::TextureSampleType::Depth, flat),
        binding::texture(9, fragment, colour, flat),
        binding::texture(10, fragment, wgpu::TextureSampleType::Uint, flat),
        binding::uniform(11, fragment, PICTURE_BYTES),
        binding::uniform(12, fragment, VALUES_BYTES),
    ]
}
