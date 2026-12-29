//! Acceleration structure layouts used for dispatch and pipeline preparation.
/// Bytes of one triangle: a corner and the two sides from it.
pub(super) const TRIANGLE_BYTES: usize = size_of::<[[f32; 4]; 3]>();

pub(super) fn create_tlas(device: &wgpu::Device, capacity: u32) -> wgpu::Tlas {
    device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("scene ray structure"),
        max_instances: capacity,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    })
}
