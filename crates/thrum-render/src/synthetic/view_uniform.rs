//! A camera owns its uniform allocation and the two aligned records that alternate
//! as frames are presented. All producers and readers select the same slot.

use super::view::VIEW_BYTES;
use crate::{device::draws::draw_witness_usage, error::RenderError, records::ViewRecord};
use wgpu::util::DeviceExt;

const SLOTS: u32 = 2;

#[derive(Clone, Copy)]
struct Layout {
    stride: u32,
}

impl Layout {
    fn checked(limits: &wgpu::Limits) -> Result<Self, RenderError> {
        let alignment = limits.min_uniform_buffer_offset_alignment.max(1);
        let stride = u32::try_from(VIEW_BYTES)
            .expect("view record fits u32")
            .checked_add(alignment - 1)
            .map(|bytes| bytes / alignment * alignment)
            .filter(|stride| *stride <= u32::MAX / SLOTS)
            .ok_or(RenderError::ViewBufferCapacity)?;
        let layout = Self { stride };
        if layout.capacity() > limits.max_buffer_size {
            return Err(RenderError::ViewBufferCapacity);
        }
        Ok(layout)
    }

    fn capacity(self) -> u64 {
        u64::from(self.stride) * u64::from(SLOTS)
    }

    fn offset(self, revision: u64) -> u32 {
        self.stride * u32::from(revision & 1 != 0)
    }
}

pub(super) struct ViewUniform {
    buffer: wgpu::Buffer,
    layout: Layout,
}

impl ViewUniform {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        limits: &wgpu::Limits,
        initial: &[u8; VIEW_BYTES],
    ) -> Result<Self, RenderError> {
        let layout = Layout::checked(limits)?;
        Ok(Self::allocate(
            device,
            queue,
            layout,
            "synthetic ABI2 view",
            initial,
        ))
    }

    pub(super) fn for_camera(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        initial: &ViewRecord,
    ) -> Self {
        Self::allocate(
            device,
            queue,
            self.layout,
            "per-camera ABI2 view",
            bytemuck::cast_ref(initial),
        )
    }

    fn allocate(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: Layout,
        label: &'static str,
        initial: &[u8; VIEW_BYTES],
    ) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: layout.capacity(),
            usage: wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::COPY_DST
                | draw_witness_usage(),
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, initial);
        Self { buffer, layout }
    }

    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(super) fn offset(&self, revision: u64) -> u32 {
        self.layout.offset(revision)
    }

    pub(super) fn active(&self, revision: u64) -> (&wgpu::Buffer, u64) {
        (&self.buffer, u64::from(self.offset(revision)))
    }

    pub(super) fn write(&self, queue: &wgpu::Queue, revision: u64, record: &ViewRecord) {
        let (buffer, offset) = self.active(revision);
        queue.write_buffer(buffer, offset, bytemuck::bytes_of(record));
    }

    /// The unshaken mark pass can run against either slot of the same view.
    pub(super) fn steady(&self, device: &wgpu::Device, record: &ViewRecord) -> wgpu::Buffer {
        let offsets = [self.offset(0) as usize, self.offset(1) as usize];
        let mut bytes = vec![0_u8; offsets[1] + VIEW_BYTES];
        for at in offsets {
            bytes[at..at + VIEW_BYTES].copy_from_slice(bytemuck::bytes_of(record));
        }
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("steady view"),
            contents: &bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        })
    }
}

/// Every camera pass starts at the selected record. A bucketed draw
/// replaces its second dynamic offset as it enters each geometry segment.
pub(super) struct ViewBinding<'a> {
    group: &'a wgpu::BindGroup,
    offsets: [u32; 2],
    count: usize,
}

impl<'a> ViewBinding<'a> {
    pub(super) fn new(group: &'a wgpu::BindGroup, offset: u32, bucketed: bool) -> Self {
        Self {
            group,
            offsets: [offset, 0],
            count: 1 + usize::from(bucketed),
        }
    }

    pub(super) fn render(self, pass: &mut wgpu::RenderPass<'_>, slot: u32) {
        pass.set_bind_group(slot, self.group, &self.offsets[..self.count]);
    }

    pub(super) fn compute(self, pass: &mut wgpu::ComputePass<'_>, slot: u32) {
        pass.set_bind_group(slot, self.group, &self.offsets[..self.count]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_slots_are_aligned_and_survive_revision_wrap() {
        for alignment in [0, 1, 16, 256, 512] {
            let limits = wgpu::Limits {
                min_uniform_buffer_offset_alignment: alignment,
                ..Default::default()
            };
            let layout = Layout::checked(&limits).unwrap();
            let alignment = u64::from(alignment.max(1));
            let stride = (VIEW_BYTES as u64).div_ceil(alignment) * alignment;
            assert_eq!(layout.capacity(), 2 * stride);
            for revision in [0, 1, 2, 3, u64::MAX - 1, u64::MAX] {
                assert_eq!(u64::from(layout.offset(revision)), (revision % 2) * stride);
            }
        }
    }

    #[test]
    fn capacity_must_hold_both_records_and_their_dynamic_offsets() {
        let mut limits = wgpu::Limits::default();
        limits.max_buffer_size = Layout::checked(&limits).unwrap().capacity();
        assert!(Layout::checked(&limits).is_ok());
        limits.max_buffer_size -= 1;
        assert!(matches!(
            Layout::checked(&limits),
            Err(RenderError::ViewBufferCapacity)
        ));
        limits.max_buffer_size = u64::MAX;
        for alignment in [u32::MAX, 1 << 31] {
            limits.min_uniform_buffer_offset_alignment = alignment;
            assert!(matches!(
                Layout::checked(&limits),
                Err(RenderError::ViewBufferCapacity)
            ));
        }
    }
}
