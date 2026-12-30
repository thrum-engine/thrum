//! Displayed rain settings shared by the global bands and the spatial field.

pub(super) const STREAK_COUNT: u32 = 3200;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct RainSurface {
    pub(super) lengths: [f32; 4],
    pub(super) canopy: [f32; 4],
    pub(super) grid: [f32; 4],
    pub(super) footprint_scale: [f32; 4],
    pub(super) streak: [f32; 4],
    pub(super) local_field: [f32; 4],
    pub(super) handover: [f32; 4],
    pub(super) region: [f32; 4],
    pub(super) tiles: [f32; 4],
    pub(super) wind: [f32; 4],
    pub(super) events: [f32; 4],
    pub(super) weather: [f32; 4],
    pub(super) weather_size: [f32; 4],
    pub(super) moving: [f32; 4],
}
