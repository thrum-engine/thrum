//! Material resources shared by the scene's placement and model draws.
//! Copies and foliage borrow these without borrowing the pass lists they help build.

use std::cell::Cell;
use thrum_render::contribution::SceneSurface;

use super::scene_group::SceneGroups;

pub(crate) struct MaterialBindings {
    pub(super) device: thrum_render::runtime::PipelineDevice,
    pub(super) queue: wgpu::Queue,
    pub(super) material_layout: wgpu::BindGroupLayout,
    clock: Clock,
    pub(super) scene_groups: SceneGroups,
    pub(super) defaults: [wgpu::TextureView; 3],
    pub(super) sampler: wgpu::Sampler,
}

impl MaterialBindings {
    pub(super) fn new(
        surface: &SceneSurface<'_>,
        defaults: [wgpu::TextureView; 3],
        sampler: wgpu::Sampler,
    ) -> Self {
        Self {
            device: surface.device.clone(),
            queue: surface.queue.clone(),
            material_layout: surface.material_layout.clone(),
            clock: Clock::new(surface.device),
            scene_groups: SceneGroups::new(surface, &defaults, &sampler),
            defaults,
            sampler,
        }
    }

    pub(super) fn clock_entry(&self) -> wgpu::BindGroupEntry<'_> {
        self.clock.entry()
    }

    pub(super) fn buffer(&self, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Stage this frame's committed simulation seconds for every rigid material group.
    pub(super) fn write_clock(&self, time: &thrum_render::contribution::EffectTime) {
        self.clock.write(&self.queue, time);
    }

    /// The clock bits staged for the frame being recorded or last submitted.
    #[cfg(feature = "draw-probe")]
    pub(super) fn clock_bits(&self) -> u32 {
        self.clock.staged.get()
    }
}

/// The committed world time that material hooks read through `cooked_simulation_seconds()`.
///
/// One uniform per prepared generation is shared by every rigid placement, main and secondary
/// view and hook variant. The value is a function of the frame's committed endpoint alone, so a
/// discarded, captured or repeated recording stages either the same bits or bits the next
/// recording replaces before its own submission: queue writes land in order at submission.
struct Clock {
    buffer: wgpu::Buffer,
    /// The bits last staged, so a held endpoint uploads nothing.
    staged: Cell<u32>,
}

impl Clock {
    fn new(device: &wgpu::Device) -> Self {
        // Created zeroed, which is the value at tick zero.
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cooked clock"),
                size: crate::material::surface::CLOCK_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            staged: Cell::new(0),
        }
    }

    fn entry(&self) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding: crate::material::surface::CLOCK_BINDING,
            resource: self.buffer.as_entire_binding(),
        }
    }

    fn write(&self, queue: &wgpu::Queue, time: &thrum_render::contribution::EffectTime) {
        if let Some(record) = stage_clock(&self.staged, time) {
            queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&record));
        }
    }
}

/// The record to upload for `time`, or `None` when `staged` already holds its bits.
pub(super) fn stage_clock(
    staged: &Cell<u32>,
    time: &thrum_render::contribution::EffectTime,
) -> Option<[f32; 4]> {
    let seconds = simulation_seconds(time);
    let bits = seconds.to_bits();
    if staged.get() == bits {
        return None;
    }
    staged.set(bits);
    Some([seconds, 0.0, 0.0, 0.0])
}

/// Seconds at the committed endpoint: source tick times tick duration in f64, rounded once to
/// f32. Alpha, display phase, epoch, timeline and capture never enter it.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "the clock contract rounds the exact f64 product once to the shader's f32"
)]
pub(super) fn simulation_seconds(time: &thrum_render::contribution::EffectTime) -> f32 {
    (time.tick as f64 * time.tick_duration.as_secs_f64()) as f32
}
