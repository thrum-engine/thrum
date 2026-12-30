//! Shared cut buffers. History binds their header and the surface also reads the faces.
use super::rest::RestMesh;
use crate::optics::HullHistory;
use bytemuck::{Pod, Zeroable};
use thrum_render::{binding, runtime::PipelineDevice};

const HULLS: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Parameters {
    // The lens image reads the face count and wet flag. The history
    // comparison reads one wet flag per side from the next two words.
    pub(super) cut: [u32; 4],
    pub(super) before_projection: [[f32; 4]; 4],
    pub(super) before_extent: [u32; 2],
    pub(super) extent: [u32; 2],
    // Current side, current lens admitted, prior lens admitted, history valid.
    pub(super) state: [u32; 4],
    pub(super) hull_count: [u32; 4],
    pub(super) hulls: [HullHistory; HULLS],
}

// The portable surface has no free fragment storage slot for displaced
// faces. Read the cut header, frame inputs and bed light through the lens
// history slot already available to every draw. Faces start after this range.
pub(super) const PREFIX_BYTES: u64 =
    size_of::<Parameters>() as u64 + (BED_COLUMNS * COVER) as u64 * 16;
pub(crate) const COVER: u32 = 64;
pub(crate) const BED_COLUMNS: u32 = 3;
pub(crate) const FACES: u64 = 32_768;
const CELL_BYTES: u64 = 16;
const FACE_BYTES: u64 = 80;
pub(crate) const OUTPUT: u32 = 22;
const MESH: u32 = 23;
const INPUT: u32 = 24;

#[derive(Clone)]
pub(crate) struct Buffers {
    pub(super) input: wgpu::Buffer,
    pub(super) output: wgpu::Buffer,
}

impl Buffers {
    pub(crate) fn new(
        device: &PipelineDevice,
        rest: &RestMesh,
        vertex_bytes: u64,
    ) -> Result<Self, String> {
        let create = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | usage,
                mapped_at_creation: false,
            })
        };
        let input_bytes = 32 + rest.cell_capacity() * CELL_BYTES;
        let output_bytes = PREFIX_BYTES + FACES * FACE_BYTES;
        if input_bytes.max(output_bytes).max(vertex_bytes)
            > device.limits().max_storage_buffer_binding_size
        {
            return Err("the lens mesh exceeds the device's storage binding size".into());
        }
        Ok(Self {
            input: create("lens rest cells", input_bytes, wgpu::BufferUsages::empty()),
            output: create(
                "lens displaced faces",
                output_bytes,
                wgpu::BufferUsages::VERTEX,
            ),
        })
    }

    pub(crate) fn render_bindings() -> [wgpu::BindGroupLayoutEntry; 3] {
        [OUTPUT, MESH, INPUT]
            .map(|slot| binding::storage(slot, wgpu::ShaderStages::FRAGMENT, true, 0))
    }

    pub(crate) fn render_entries<'a>(
        &'a self,
        mesh: &'a wgpu::Buffer,
    ) -> [wgpu::BindGroupEntry<'a>; 3] {
        [(OUTPUT, &self.output), (MESH, mesh), (INPUT, &self.input)].map(|(binding, buffer)| {
            wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            }
        })
    }
}

pub(crate) fn vertex_field(entry: &wgpu::BindGroupLayoutEntry) -> bool {
    entry.binding < 33
        && (entry.visibility.contains(wgpu::ShaderStages::VERTEX)
            || [MESH, INPUT].contains(&entry.binding))
}
