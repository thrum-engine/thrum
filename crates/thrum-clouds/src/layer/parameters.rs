//! The records consumed by params.wgsl and their weather projections.
use thrum_cloud_model::{State, Type};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Uniform {
    pub(super) weather: [[f32; 4]; 4],
    pub(super) physical: [f32; 4],
    pub(super) erosion: [f32; 4],
    pub(super) scattering: [f32; 4],
    pub(super) drift: [f32; 4],
    pub(super) heights: [f32; 4],
    pub(super) light_samples: u32,
    pub(super) sun_angular_radius: f32,
    pub(super) render_extent: [u32; 2],
    /// What the last frame is good for (nothing, all of it, no more than the fresh neighbours say,
    /// or to follow clouds with and to carry nothing of), the frame's number, the stride, and
    /// whether every texel is traced.
    pub(super) temporal: [u32; 4],
    pub(super) noise: [f32; 4],
    pub(super) bank_noise: [f32; 4],
    pub(super) density_profile: [f32; 2],
    pub(super) per_pixel_stops: u32,
    pub(super) ground_stops: u32,
    pub(super) active_extent: [u32; 2],
    pub(super) sample_cap: u32,
    pub(super) field_overlay: u32,
    pub(super) inverse_raster: [[f32; 4]; 4],
    pub(super) previous_raster: [[f32; 4]; 4],
    pub(super) volume: [f32; 4],
    pub(super) puff_noise: [f32; 4],
    /// The camera of the history's submission, for matching retained surface stops.
    pub(super) previous_camera: [f32; 4],
    /// The share of sunlight the clouds return, the samples in which a step doubles, then the
    /// share of a clear day's light that the ground is expected to get, and the share of a far sky's
    /// gaps that banks close.
    pub(super) look: [f32; 4],
    /// The high ice's optical depth, and how far the wind has carried it in x and z.
    pub(super) high: [f32; 4],
    /// What a thunderhead takes from the light of the deck it stands over, as [`tower_shade`] has it.
    pub(super) tower: [f32; 4],
}

/// The period of the high ice's noise in metres, as `layer/ice.wgsl` has it. Every read of it is a
/// whole number of times finer.
const ICE_PERIOD: f64 = 52_000.0;

/// Where a thunderhead stands in the world in x and z, the light that it takes from a deck there as
/// a share of what it leaves, and one over the square of the metres at which that is half.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a world position narrows as the camera's does"
)]
pub(super) fn tower_shade(state: &State, base: f64, travel: [f64; 2], eye: f64) -> [f32; 4] {
    let Some(tower) = state.parameters().tower else {
        return [0.0; 4];
    };
    let shade = tower.shade(eye - base);
    [
        (tower.centre[0] + travel[0]) as f32,
        (tower.centre[1] + travel[1]) as f32,
        shade.lost as f32,
        shade.reach.powi(-2) as f32,
    ]
}

/// The ice stands thinnest in a dry sky, and a closed deck hides it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "wrapped at the noise's period"
)]
pub(super) fn high_ice(depth: f64, kind: Type, coverage: f64, travel: [f64; 2]) -> [f32; 4] {
    let smooth = |share: f64| {
        let share = share.clamp(0.0, 1.0);
        share * share * (3.0 - 2.0 * share)
    };
    let shown = smooth(coverage / 0.3) * (1.0 - smooth((kind.deck - 0.55) / 0.4));
    // The wind up there is stronger than the one that moves the heaps.
    let [x, z] = travel.map(|axis| (1.7 * axis).rem_euclid(ICE_PERIOD) as f32);
    [(depth * shown) as f32, x, z, 0.0]
}

pub(crate) fn parameter_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cloud layer parameters"),
        size: size_of::<Uniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
