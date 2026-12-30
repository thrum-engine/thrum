//! One stable input slot per placement. Each submitted view compacts its own
//! visible slots and carries its own previous sample on the device.
use super::requests::Requests;
use crate::draw::model::Look;
use crate::records::DRAW_ARGS_BYTES;
use crate::skin::{DRAW_LABEL, resident::Resident};
use crate::{AnimationStats, CookedDrawPath};
use bytemuck::{Pod, Zeroable};
use std::{cell::RefCell, ops::Range};
use thrum_render::{
    binding,
    contribution::{ContributionFrame, SecondaryViewFrame, SunLayerKey},
    runtime::PipelineDevice,
};
use wgpu::{BufferUsages as U, ShaderStages as S};

const RECORD: &str = include_str!("../far.wgsl");
const TEXTURE: &str = include_str!("../texture.wgsl");
pub(super) fn shader(shadow: bool) -> String {
    let entry = if shadow {
        include_str!("../far_shadow.wgsl")
    } else {
        include_str!("../far_forward.wgsl")
    };
    format!("{RECORD}\n{TEXTURE}\n{entry}")
}

use crate::records::FarRecord as Record;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum View {
    Camera(Option<usize>),
    Sun(SunLayerKey),
}

/// A camera selects by sphere against its seven normalised planes. A Sun
/// pass instead selects from the layer memberships obtained during admission.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Selection {
    options: [u32; 4],
    planes: [[f32; 4]; 7],
}

impl Selection {
    fn new(
        index: usize,
        indirect: bool,
        view: View,
        frame: &ContributionFrame,
        views: &[SecondaryViewFrame],
        radius: f32,
    ) -> Self {
        let mut result = Self {
            options: [
                u32::try_from(index).expect("bounded view count"),
                u32::from(indirect),
                u32::from(frame.history_reset),
                0,
            ],
            planes: [[0.; 4]; 7],
        };
        let matrix = match view {
            View::Sun(_) => return result,
            View::Camera(None) => frame.view_proj,
            View::Camera(Some(slot)) => {
                let record = views
                    .iter()
                    .find(|v| v.index == slot)
                    .expect("active camera")
                    .record;
                if record.options[0] != 0. {
                    result.planes[6] = record.clip_plane;
                }
                record.view_proj
            }
        };
        result.options[3] = radius.to_bits();
        let [x, y, z, w] = glam::Mat4::from_cols_array_2d(&matrix)
            .transpose()
            .to_cols_array_2d()
            .map(glam::Vec4::from);
        for (out, p) in result
            .planes
            .iter_mut()
            .zip([w + x, w - x, w + y, w - y, z, w - z])
        {
            *out = (p / p.truncate().length().max(f32::EPSILON)).into();
        }
        result
    }
}

pub(super) struct Selector {
    layout: wgpu::BindGroupLayout,
    select: thrum_render::runtime::ComputePipeline,
    path: CookedDrawPath,
}

impl Selector {
    pub(super) fn new(device: &PipelineDevice, flags: Option<wgpu::DownlevelFlags>) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(DRAW_LABEL),
            entries: &[
                binding::storage(0, S::COMPUTE, true, 0),
                binding::storage(1, S::COMPUTE, false, 0),
                binding::storage(2, S::COMPUTE, false, 0),
                binding::storage(3, S::COMPUTE, false, 0),
                binding::uniform(4, S::COMPUTE, size_of::<Selection>() as u64),
            ],
        });
        let pipeline = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(DRAW_LABEL),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(DRAW_LABEL),
            source: wgpu::ShaderSource::Wgsl(
                format!("{RECORD}\n{}", include_str!("../select.wgsl")).into(),
            ),
        });
        let select = device.compute(&wgpu::ComputePipelineDescriptor {
            label: Some(DRAW_LABEL),
            layout: Some(&pipeline),
            module: &module,
            entry_point: Some("select_far"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        Self {
            layout: layout.into_raw(),
            select,
            path: CookedDrawPath::select(flags),
        }
    }
}

/// Shared inputs for all the distant skin batches staged on this picture.
pub(super) struct Stage<'a> {
    pub(super) device: &'a wgpu::Device,
    pub(super) queue: &'a wgpu::Queue,
    pub(super) selector: &'a Selector,
    pub(super) layout: &'a wgpu::BindGroupLayout,
    pub(super) frame: &'a ContributionFrame,
    pub(super) views: &'a [SecondaryViewFrame],
}

pub(super) struct Member<'a> {
    pub(super) record: Option<Record>,
    pub(super) requests: &'a RefCell<Requests>,
}

struct List {
    view: View,
    select: wgpu::BindGroup,
    draw: wgpu::BindGroup,
    args: wgpu::Buffer,
    params: wgpu::Buffer,
    active: bool,
}

pub(super) struct Batch {
    members: Vec<usize>,
    records: Vec<Record>,
    input: wgpu::Buffer,
    texture: wgpu::TextureView,
    lists: Vec<List>,
    /// The indices of each draw: the whole skin, or each part of a model.
    draws: Vec<Range<u32>>,
    indirect: bool,
}

pub(super) fn args_usage(path: CookedDrawPath) -> U {
    if path == CookedDrawPath::Indirect {
        U::STORAGE | U::COPY_DST | U::INDIRECT
    } else {
        U::STORAGE
    }
}

fn buffer(device: &wgpu::Device, size: u64, usage: U) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(DRAW_LABEL),
        size,
        usage,
        mapped_at_creation: false,
    })
}

impl Batch {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        selector: &Selector,
        members: Vec<usize>,
        resident: &Resident,
        look: &Look,
    ) -> Self {
        let rig = resident.locomotion.as_ref().expect("grouped rig");
        let matrices = rig.set().pose_texture().expect("grouped rows");
        let width = u32::try_from(rig.joint_count() * 4).expect("bounded joints");
        let height = u32::try_from(matrices.len() / rig.joint_count()).expect("bounded rows");
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(DRAW_LABEL),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            bytemuck::cast_slice(matrices),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 16),
                rows_per_image: None,
            },
            size,
        );
        let input = buffer(
            device,
            (members.len() * size_of::<Record>()) as u64,
            U::STORAGE | U::COPY_DST,
        );
        // An unworn skin still needs one argument record to bind.
        let draws = match look.model() {
            Some(parts) if !parts.is_empty() => {
                parts.iter().map(|part| part.indices.clone()).collect()
            }
            _ => std::iter::once(0..resident.count).collect(),
        };
        Self {
            records: Vec::with_capacity(members.len()),
            members,
            input,
            texture: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            lists: Vec::new(),
            draws,
            indirect: selector.path == CookedDrawPath::Indirect,
        }
    }

    fn list(&self, stage: &Stage<'_>, view: View) -> List {
        let device = stage.device;
        let pairs = buffer(device, 2 * self.input.size(), U::STORAGE);
        let history = buffer(device, self.input.size(), U::STORAGE);
        let args = buffer(
            device,
            DRAW_ARGS_BYTES * self.draws.len() as u64,
            args_usage(stage.selector.path),
        );
        let params = buffer(
            device,
            size_of::<Selection>() as u64,
            U::UNIFORM | U::COPY_DST,
        );
        let mut binding = 0;
        let entries = [&self.input, &pairs, &args, &history, &params].map(|b| {
            let entry = wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            };
            binding += 1;
            entry
        });
        let select = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(DRAW_LABEL),
            layout: &stage.selector.layout,
            entries: &entries,
        });
        let draw = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(DRAW_LABEL),
            layout: stage.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: pairs.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.texture),
                },
            ],
        });
        List {
            view,
            select,
            draw,
            args,
            params,
            active: false,
        }
    }

    pub(super) fn has_active_lists(&self) -> bool {
        self.lists.iter().any(|l| l.active)
    }

    fn count(&self) -> u32 {
        u32::try_from(self.members.len()).expect("storage buffer capacity")
    }

    pub(super) fn stage<'a>(
        &mut self,
        stage: &Stage<'_>,
        radius: f32,
        member: impl Fn(usize) -> Member<'a>,
        stats: &mut AnimationStats,
    ) {
        let frame = stage.frame;
        let views = stage.views;
        let queue = stage.queue;
        for list in &mut self.lists {
            list.active = false;
        }
        let cameras = std::iter::once(View::Camera(None))
            .chain(views.iter().map(|v| View::Camera(Some(v.index))));
        let layers = frame
            .sun_layers
            .as_slice()
            .iter()
            .chain(views.iter().flat_map(|v| v.sun_layers.as_slice()))
            .map(|l| View::Sun(l.key));
        for view in cameras.chain(layers) {
            let index = self
                .lists
                .iter()
                .position(|l| l.view == view)
                .unwrap_or_else(|| {
                    self.lists.push(self.list(stage, view));
                    self.lists.len() - 1
                });
            let list = &mut self.lists[index];
            list.active = true;
            let radius = radius
                + thrum_asset::animation::MAX_BODY_DROP
                + thrum_asset::animation::MAX_REACH_CORRECTION;
            let params = Selection::new(index, self.indirect, view, frame, views, radius);
            queue.write_buffer(&list.params, 0, bytemuck::bytes_of(&params));
            if self.indirect {
                let args: Vec<[u32; 5]> = self
                    .draws
                    .iter()
                    .map(|draw| [draw.end - draw.start, 0, draw.start, 0, 0])
                    .collect();
                queue.write_buffer(&list.args, 0, bytemuck::cast_slice(&args));
            }
        }
        self.records.clear();
        for &idx in &self.members {
            let instance = member(idx);
            let Some(mut record) = instance.record else {
                self.records.push(Record::zeroed());
                continue;
            };
            for (i, list) in self.lists.iter().enumerate() {
                if list.active
                    && let View::Sun(key) = list.view
                    && instance.requests.borrow().casts(key)
                {
                    record.views[i / 32] |= 1 << (i % 32);
                }
            }
            self.records.push(record);
        }
        let bytes = Record::stage(&self.records, stats, stage.selector.path);
        queue.write_buffer(&self.input, 0, bytes);
    }
}

impl Selector {
    pub(super) fn select<'a>(
        &self,
        batches: impl Iterator<Item = &'a RefCell<Batch>>,
        pass: &mut wgpu::ComputePass<'_>,
    ) {
        pass.set_pipeline(&self.select);
        for batch in batches {
            let batch = batch.borrow();
            for list in batch.lists.iter().filter(|l| l.active) {
                pass.set_bind_group(0, &list.select, &[]);
                pass.dispatch_workgroups(batch.count().div_ceil(64), 1, 1);
            }
        }
    }
}

/// A draw can only bind arguments belonging to this batch and active view.
pub(super) struct Draw<'a> {
    list: &'a List,
    batch: &'a Batch,
}

impl Batch {
    pub(super) fn active(&self, view: View) -> Option<Draw<'_>> {
        let list = self.lists.iter().find(|l| l.active && l.view == view)?;
        Some(Draw { list, batch: self })
    }
}

impl Draw<'_> {
    pub(super) fn bind(&self, pass: &mut wgpu::RenderPass<'_>, group: u32) {
        pass.set_bind_group(group, &self.list.draw, &[]);
    }

    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, index: usize) {
        if self.batch.indirect {
            pass.draw_indexed_indirect(&self.list.args, index as u64 * DRAW_ARGS_BYTES);
        } else {
            pass.draw_indexed(self.batch.draws[index].clone(), 0, 0..self.batch.count());
        }
    }
}
