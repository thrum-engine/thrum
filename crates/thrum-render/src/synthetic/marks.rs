//! What a game marks in a picture: an outline round a thing, and the number by which its own picture shader
//! knows it.
//!
//! Marked things are drawn once more after the frame, as a pick draws the things of a pixel: with the frame's
//! own pipelines, buffers and bindings, so that a pose, a hole and a point that a shader moved all count. The
//! display reads where they are seen. The view is not shaken, so that an outline stands still. A picture that
//! marks nothing pays one comparison, and a scene that never does prepares none of this.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wgpu::util::DeviceExt;

use super::{
    CompiledPass, DEPTH_FORMAT, GraphColorAttachment, GraphTextures, MOTION_FORMAT,
    PreparedSynthetic, REACTIVE_FORMAT, RenderError, SCENE_FORMAT, SceneContext,
    forward::CameraDraw,
};
use crate::{
    binding,
    graph::{
        Access, AccessKind, FrameGraph, PassBody, PassScope, PipelineKey, ResourceDescriptor,
        ResourceId, ResourceScope, TextureKind,
    },
    pass_key::{PassKey, PipelineRole},
    pick::{PickPass, PickView, Thing},
    runtime::{DeviceSite, RenderPipeline},
    shaders::wgsl,
};

/// The colours of the marks that are seen, and their numbers.
pub(super) const FORMATS: [wgpu::TextureFormat; 2] = [
    wgpu::TextureFormat::Rgba8UnormSrgb,
    wgpu::TextureFormat::R8Uint,
];
/// The most kinds of mark in a picture. Things with the same colour and number are of one kind.
pub const MOST_KINDS: usize = 8;

/// A colour of the outline in linear light, or none, and a number for the game's picture shader.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    /// The colour of the line round it.
    pub outline: Option<[f32; 3]>,
    /// What `thrum_tag` answers for it. Zero is what everything else has.
    pub number: u8,
}

/// The marks of one picture. Clones share them: a game writes one, the renderer reads another.
#[derive(Clone, Default)]
pub struct Marks(Arc<Mutex<Kinds>>);

/// The things of each kind of mark.
type Kinds = Vec<(Mark, Vec<Thing>)>;

impl std::fmt::Debug for Marks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Marks").field(&*self.held()).finish()
    }
}

impl PartialEq for Marks {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Marks {
    fn held(&self) -> MutexGuard<'_, Kinds> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Mark these things in the next picture, and nothing else. Whatever is of a kind past the last of
    /// [`MOST_KINDS`] goes unmarked, and the answer is whether everything has its mark.
    pub fn show(&self, marks: impl IntoIterator<Item = (Mark, Thing)>) -> bool {
        let mut held = self.held();
        held.clear();
        let mut all = true;
        for (mark, thing) in marks {
            if let Some((_, things)) = held.iter_mut().find(|(kind, _)| *kind == mark) {
                things.push(thing);
            } else if held.len() < MOST_KINDS {
                held.push((mark, vec![thing]));
            } else {
                all = false;
            }
        }
        all
    }

    /// Whether the next picture has any, and whether one of them is an outline.
    pub(super) fn any(&self) -> [bool; 2] {
        let held = self.held();
        let outlined = held.iter().any(|(mark, _)| mark.outline.is_some());
        [!held.is_empty(), outlined]
    }
}

/// The images of one target that say where marks are seen.
#[derive(Clone)]
pub(super) struct Resources {
    pub(super) seen: [ResourceId; 2],
}

/// What finds out where a marked thing is seen, prepared with a scene that may have some.
#[derive(Clone)]
pub(super) struct Prepared {
    pub(super) marks: Marks,
    seen: RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

/// What a target has of its own.
pub(super) struct Target {
    seen: [wgpu::TextureView; 2],
    /// Where marked things are drawn, with the formats that their pipelines want.
    drawn: [wgpu::TextureView; 3],
    depth: wgpu::TextureView,
}

impl Target {
    pub(super) fn new(
        device: &wgpu::Device,
        textures: &GraphTextures,
        ids: &Resources,
        [width, height]: [u32; 2],
    ) -> Result<Self, RenderError> {
        let view = |id| {
            let texture = textures.texture(id).ok_or(RenderError::GraphPassMismatch)?;
            Ok::<_, RenderError>(texture.create_view(&wgpu::TextureViewDescriptor::default()))
        };
        let own = |format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("marked things"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        // Nobody reads the colours that a thing is drawn with here.
        let colour = |format| own(format, wgpu::TextureUsages::TRANSIENT_ATTACHMENT);
        Ok(Self {
            seen: [view(&ids.seen[0])?, view(&ids.seen[1])?],
            drawn: [SCENE_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT].map(colour),
            depth: own(DEPTH_FORMAT, wgpu::TextureUsages::TEXTURE_BINDING),
        })
    }

    pub(super) fn seen(&self) -> [&wgpu::TextureView; 2] {
        self.seen.each_ref()
    }
}

impl Prepared {
    pub(super) fn new(device: &DeviceSite, marks: Marks) -> Self {
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let depth = |at| {
            binding::texture(
                at,
                fragment,
                wgpu::TextureSampleType::Depth,
                wgpu::TextureViewDimension::D2,
            )
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("marks"),
            entries: &[depth(0), depth(1), binding::uniform(2, fragment, 32)],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("marks"),
            source: wgpu::ShaderSource::Wgsl(wgsl!("synthetic/marks.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("marks"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let seen = device.render(&wgpu::RenderPipelineDescriptor {
            label: Some("marks"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("marks_screen"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("marks_seen"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &FORMATS.map(|format| Some(format.into())),
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            marks,
            seen,
            layout: layout.into_raw(),
        }
    }
}

/// Declare the images and the pass that fills them, after everything solid is drawn.
pub(super) fn append_graph(
    graph: &mut FrameGraph,
    keys: &mut std::collections::BTreeSet<PipelineKey>,
    base: PipelineKey,
    [width, height]: [u32; 2],
    depth: &ResourceId,
) -> Result<(Resources, usize), RenderError> {
    let mut accesses = vec![Access::new(depth.clone(), 0..1, AccessKind::SampledRead)];
    let mut image = |format| {
        let id = graph.resource(
            ResourceDescriptor::Texture {
                dimension: TextureKind::D2,
                width,
                height,
                layers: 1,
                mips: 1,
                samples: 1,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
            },
            ResourceScope::Transient,
        )?;
        accesses.push(Access::new(id.clone(), 0..1, AccessKind::AttachmentClear));
        Ok::<_, RenderError>(id)
    };
    let seen = [image(FORMATS[0])?, image(FORMATS[1])?];
    let key = PipelineRole::Marks.key(base);
    keys.insert(key);
    let pass = graph.declare(
        PassKey::Marks,
        PassBody {
            scope: PassScope::View(1),
            pipeline: Some(key),
            accesses,
            external_side_effect: false,
        },
    );
    Ok((Resources { seen }, pass))
}

/// The part of a picture that some things may be in: left, top, width and height in the scene's pixels.
fn region(boxes: impl Iterator<Item = [f32; 4]>, [w, h]: [u32; 2]) -> [u32; 4] {
    let whole = boxes.reduce(|all, one| {
        [
            all[0].min(one[0]),
            all[1].min(one[1]),
            all[2].max(one[2]),
            all[3].max(one[3]),
        ]
    });
    let Some([left, top, right, bottom]) = whole else {
        return [0; 4];
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "held to the picture"
    )]
    let held = |at: f32, side: u32| at.clamp(0.0, side as f32) as u32;
    let [left, top] = [held(left - 2.0, w), held(top - 2.0, h)];
    let [right, bottom] = [held(right + 3.0, w), held(bottom + 3.0, h)];
    [
        left,
        top,
        right.saturating_sub(left),
        bottom.saturating_sub(top),
    ]
}

impl PreparedSynthetic {
    /// Whether the next picture has a mark, and whether it has an outline.
    pub(super) fn marked(&self) -> [bool; 2] {
        self.marks
            .as_ref()
            .map_or([false; 2], |prepared| prepared.marks.any())
    }

    /// The frame's view with its shaking taken out, in each of the places that a frame reads its own from.
    fn steady_view(&self, device: &wgpu::Device) -> wgpu::Buffer {
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        let mut record = view.view_record(&self.view_sample, f32::from_bits(self.exposure_bits));
        record.view_proj = view.view_proj_columns();
        let mut bytes = vec![0_u8; self.view_stride as usize + size_of_val(&record)];
        for at in [0, self.view_stride as usize] {
            bytes[at..at + size_of_val(&record)].copy_from_slice(bytemuck::bytes_of(&record));
        }
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("steady view"),
            contents: &bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        })
    }
}

impl SceneContext<'_> {
    pub(super) fn marks(&mut self, compiled: &CompiledPass) -> Result<(), RenderError> {
        let missing = || RenderError::GraphPassMismatch;
        let prepared = self.prepared.marks.as_ref().ok_or_else(missing)?;
        let target = self.target.marks.as_ref().ok_or_else(missing)?;
        let ids = self.graph_ids.marks.as_ref().ok_or_else(missing)?;
        let kinds = prepared.marks.held().clone();
        if kinds.is_empty() {
            return Ok(());
        }
        // The images are cleared before anything is drawn alone.
        drop(
            compiled
                .begin_render(
                    self.encoder,
                    [0, 1].map(|at| {
                        Some(GraphColorAttachment {
                            resource: &ids.seen[at],
                            range: 0..1,
                            view: &target.seen[at],
                            clear: wgpu::Color::TRANSPARENT,
                        })
                    }),
                    None,
                    self.generation,
                    self.timings.as_deref_mut(),
                )?
                .ok_or_else(missing)?,
        );
        let device = self.prepared.capabilities.site();
        let steady = self.prepared.steady_view(device);
        let group = self
            .prepared
            .whole_view_group(device, self.target, Some(&steady));
        let drawn = self.target.drawn;
        for (mark, things) in &kinds {
            let contribution = self.contribution.as_deref();
            let boxes = things
                .iter()
                .filter_map(|thing| self.prepared.marked_box(contribution, thing, drawn));
            let [left, top, width, height] = region(boxes, drawn);
            if width == 0 || height == 0 {
                continue;
            }
            self.draw_marked(target, &group, things)?;
            let device = self.prepared.capabilities.site();
            let colour = mark.outline.map_or([0.0; 4], |[r, g, b]| [r, g, b, 1.0]);
            let shaken = self.prepared.shaken();
            let told: [f32; 8] = [
                colour[0],
                colour[1],
                colour[2],
                colour[3],
                shaken[0],
                shaken[1],
                f32::from(mark.number),
                0.0,
            ];
            let told = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mark"),
                contents: bytemuck::bytes_of(&told),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bound = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mark"),
                layout: &prepared.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&target.depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.target.depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: told.as_entire_binding(),
                    },
                ],
            });
            let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("marks"),
                color_attachments: &target.seen.each_ref().map(|view| {
                    Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })
                }),
                ..wgpu::RenderPassDescriptor::default()
            });
            pass.set_scissor_rect(left, top, width, height);
            pass.set_pipeline(&prepared.seen);
            pass.set_bind_group(0, &bound, &[]);
            pass.draw(0..3, 0..1);
        }
        Ok(())
    }

    /// Draw these things alone, for how far off each pixel of them is.
    fn draw_marked(
        &mut self,
        target: &Target,
        group: &wgpu::BindGroup,
        things: &[Thing],
    ) -> Result<(), RenderError> {
        let view = self.prepared.pending_view.as_ref();
        let view = view.unwrap_or(&self.prepared.view_sample);
        let whole = view.view_proj_columns();
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("marked things"),
            color_attachments: &target.drawn.each_ref().map(|view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                })
            }),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..wgpu::RenderPassDescriptor::default()
        });
        self.target.set_drawn_viewport(&mut pass);
        let mut picked = PickPass {
            pass: &mut pass,
            view: PickView {
                pixel: whole,
                view_proj: whole,
            },
            things: Vec::new(),
            seen: 0,
            from: 0,
            only: Some(things),
        };
        let side = self.exposure_side;
        let rows: Vec<u32> = things.iter().filter_map(Thing::row).collect();
        if !rows.is_empty() {
            self.prepared.bind_forward(
                picked.pass,
                self.target,
                group,
                side,
                CameraDraw::Forward,
            )?;
            let offset = self.prepared.view_stride * (self.target.frame_revision & 1) as u32;
            self.prepared
                .draw_rows(&mut picked, (group, offset), &|slot| rows.contains(&slot))?;
        }
        if let Some(contribution) = self.contribution.as_deref() {
            self.prepared.bind_forward(
                picked.pass,
                self.target,
                group,
                side,
                CameraDraw::Forward,
            )?;
            contribution.draw_picked(&mut picked);
        }
        Ok(())
    }
}

impl PreparedSynthetic {
    fn shaken(&self) -> [f32; 2] {
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        if view.raster_jitter_enabled() {
            view.raster_jitter_pixels()
        } else {
            [0.0; 2]
        }
    }

    /// The box that a marked thing fills on the scene as it is drawn, in its pixels, or none for one that
    /// shows nothing now.
    fn marked_box(
        &self,
        contribution: Option<&dyn crate::contribution::SceneContribution>,
        thing: &Thing,
        drawn: [u32; 2],
    ) -> Option<[f32; 4]> {
        let filled = match thing {
            Thing::Instance(slot) => self.row_box(*slot),
            _ => contribution?.thing_bounds(thing),
        }?;
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        let corners = crate::pick::box_corners(filled);
        crate::pick::screen_box(view.view_proj_columns(), corners, drawn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_of_one_mark_are_drawn_together_and_a_ninth_kind_is_left_out() {
        let marks = Marks::default();
        assert_eq!(marks.any(), [false; 2]);
        let gold = Mark {
            outline: Some([1.0, 0.8, 0.2]),
            number: 0,
        };
        let numbered = |number| Mark {
            outline: None,
            number,
        };
        assert!(marks.show([(gold, Thing::Instance(3)), (gold, Thing::Instance(4))]));
        assert_eq!(marks.held().len(), 1);
        assert_eq!(marks.any(), [true; 2]);
        assert!(marks.show((1..=8).map(|number| (numbered(number), Thing::Instance(1)))));
        assert_eq!(marks.any(), [true, false]);
        assert!(!marks.show((1..=9).map(|number| (numbered(number), Thing::Instance(1)))));
        assert_eq!(marks.held().len(), MOST_KINDS);
    }

    #[test]
    fn a_region_holds_every_box_and_stays_in_the_picture() {
        let boxes = [[10.0, 20.0, 30.0, 40.0], [-50.0, 25.0, 12.0, 60.0]];
        assert_eq!(region(boxes.into_iter(), [100, 50]), [0, 18, 33, 32]);
        assert_eq!(region(std::iter::empty(), [100, 50]), [0; 4]);
        let [_, _, wide, _] = region([[200.0, 0.0, 300.0, 9.0]].into_iter(), [100, 50]);
        assert_eq!(wide, 0);
    }
}
