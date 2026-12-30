//! Acceleration structure layouts used for dispatch and pipeline preparation.
/// Bytes of one triangle: a corner and the two sides from it.
pub(crate) const TRIANGLE_BYTES: usize = size_of::<[[f32; 4]; 3]>();

pub(crate) fn create_tlas(device: &wgpu::Device, capacity: u32) -> wgpu::Tlas {
    device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("scene ray structure"),
        max_instances: capacity,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    })
}

#[cfg(all(feature = "creation-counters", target_os = "macos"))]
/// One recorded instance from the list encoded by wgpu.
#[derive(Debug)]
pub struct RayStructureInstance {
    /// Logical scene slot, the ray query's custom data.
    pub slot: u32,
    /// Mesh arena row, or `u32::MAX` for a contribution placement.
    pub mesh_row: u32,
    /// The row-major affine transform passed to wgpu.
    pub transform: [f32; 12],
    /// Ray mask for shadows and ambient occlusion.
    pub mask: u8,
}

#[cfg(all(feature = "creation-counters", target_os = "macos"))]
impl RayStructureInstance {
    pub(crate) fn recorded(tlas: &wgpu::Tlas, mesh_rows: &[u32]) -> Vec<Self> {
        tlas.get()
            .iter()
            .flatten()
            .zip(mesh_rows)
            .map(|(instance, &mesh_row)| Self {
                slot: instance.custom_data,
                mesh_row,
                transform: instance.transform,
                mask: instance.mask,
            })
            .collect()
    }
}
