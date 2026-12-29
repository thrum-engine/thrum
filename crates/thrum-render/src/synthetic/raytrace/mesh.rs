//! A device-side triangle acceleration structure for one immutable arena row.

use super::normals::RayNormals;
use crate::error::RenderError;
use crate::synthetic::mesh_arena::row::{ArenaBuffers, MeshRow, VERTEX_BYTES};

#[derive(Clone)]
pub(in crate::synthetic) struct MeshStructure {
    pub(in crate::synthetic) blas: wgpu::Blas,
    size: wgpu::BlasTriangleGeometrySizeDescriptor,
    row: MeshRow,
    pub(in crate::synthetic) normals: Option<RayNormals>,
}

impl MeshStructure {
    pub(in crate::synthetic) fn new_with_normals(
        device: &wgpu::Device,
        row: MeshRow,
        normals: Option<RayNormals>,
    ) -> Result<Self, RenderError> {
        if row.index_count / 3 > device.limits().max_blas_primitive_count {
            return Err(RenderError::RayPrimitiveLimit);
        }
        let size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: row.vertex_count,
            index_format: Some(wgpu::IndexFormat::Uint32),
            index_count: Some(row.index_count),
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        };
        let blas = device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("mesh ray structure"),
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        Ok(Self {
            blas,
            size,
            row,
            normals,
        })
    }

    pub(in crate::synthetic) fn build<'a>(
        &'a self,
        buffers: &'a ArenaBuffers,
    ) -> wgpu::BlasBuildEntry<'a> {
        wgpu::BlasBuildEntry {
            blas: &self.blas,
            geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
                size: &self.size,
                vertex_buffer: &buffers.vertices,
                first_vertex: self.row.base_vertex,
                vertex_stride: VERTEX_BYTES,
                index_buffer: Some(&buffers.indices),
                first_index: Some(self.row.first_index),
                transform_buffer: None,
                transform_buffer_offset: None,
            }]),
        }
    }
}
