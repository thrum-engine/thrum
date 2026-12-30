//! What a game marks in a picture: an outline round a thing, and the number by which its own picture shader
//! knows it.
//!
//! Marked things are drawn once more after the frame, as a pick draws the things of a pixel: with the frame's
//! own pipelines, buffers and bindings, so that a pose, a hole and a point that a shader moved all count. The
//! display reads where they are seen. The view is not shaken, so that an outline stands still. A picture that
//! marks nothing pays one comparison, and a scene that never does prepares none of this.

mod picture;
pub use picture::{MOST_KINDS, Mark, Marks};

use wgpu::util::DeviceExt;

use super::recording::PassRecording;
use crate::{
    binding,
    device::{PipelineDevice, RenderPipeline},
    error::RenderError,
    features::programs::Shader,
    graph::{
        Access, AccessKind, FrameGraph, GraphColorAttachment, GraphTextures, PassBody, PassScope,
        PipelineKey, ResourceDescriptor, ResourceId, ResourceScope, TextureKind,
    },
    pass_key::{PassKey, PipelineRole},
    pick::Thing,
    render_config::{DEPTH_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT, SCENE_FORMAT},
};

/// The colours of the marks that are seen, and their numbers.
pub(super) const FORMATS: [wgpu::TextureFormat; 2] = [
    wgpu::TextureFormat::Rgba8UnormSrgb,
    wgpu::TextureFormat::R8Uint,
];
/// The images of one target that say where marks are seen.
#[derive(Clone)]
pub(super) struct Resources {
    pub(super) seen: [ResourceId; 2],
}

/// What finds out where a marked thing is seen, prepared with a scene that may have some.
#[derive(Clone)]
pub(super) struct Prepared {
    marks: Marks,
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
    pub(super) fn new(device: &PipelineDevice, marks: Marks) -> Self {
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
        let module = Shader::Marks.compile(device, "marks");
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
pub(super) fn region(boxes: impl Iterator<Item = [f32; 4]>, [w, h]: [u32; 2]) -> [u32; 4] {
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

impl Prepared {
    pub(super) fn marked(&self) -> [bool; 2] {
        self.marks.any()
    }

    pub(super) fn kinds(&self) -> Vec<(Mark, Vec<Thing>)> {
        self.marks.snapshot()
    }

    pub(super) fn overlay<'a>(
        &'a self,
        device: &'a PipelineDevice,
        target: &'a Target,
        depth: &'a wgpu::TextureView,
        shaken: [f32; 2],
    ) -> Overlay<'a> {
        Overlay {
            prepared: self,
            device,
            target,
            depth,
            shaken,
        }
    }
}

impl Target {
    /// Clear both images once, before drawing any of the marked things alone.
    pub(super) fn clear(
        &self,
        ids: &Resources,
        recording: PassRecording<'_>,
    ) -> Result<(), RenderError> {
        recording.render(
            [0, 1].map(|at| {
                Some(GraphColorAttachment {
                    resource: &ids.seen[at],
                    range: 0..1,
                    view: &self.seen[at],
                    clear: wgpu::Color::TRANSPARENT,
                })
            }),
            None,
        )?;
        Ok(())
    }

    pub(super) fn draw<'a>(&self, encoder: &'a mut wgpu::CommandEncoder) -> wgpu::RenderPass<'a> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("marked things"),
            color_attachments: &self.drawn.each_ref().map(|view| {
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
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..wgpu::RenderPassDescriptor::default()
        })
    }
}

/// Compare the marked things' private depth with this picture's scene depth.
pub(super) struct Overlay<'a> {
    prepared: &'a Prepared,
    device: &'a PipelineDevice,
    target: &'a Target,
    depth: &'a wgpu::TextureView,
    shaken: [f32; 2],
}

impl Overlay<'_> {
    pub(super) fn apply(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mark: Mark,
        [left, top, width, height]: [u32; 4],
    ) {
        let colour = mark.outline.map_or([0.0; 4], |[r, g, b]| [r, g, b, 1.0]);
        let told = crate::records::MarkTold {
            outline: colour,
            shaken: [self.shaken[0], self.shaken[1], f32::from(mark.number), 0.0],
        };
        let told = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mark"),
                contents: bytemuck::bytes_of(&told),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let bound = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mark"),
            layout: &self.prepared.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.target.depth),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(self.depth),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: told.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("marks"),
            color_attachments: &self.target.seen.each_ref().map(|view| {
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
        pass.set_pipeline(&self.prepared.seen);
        pass.set_bind_group(0, &bound, &[]);
        pass.draw(0..3, 0..1);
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
        assert_eq!(marks.snapshot().len(), 1);
        assert_eq!(marks.any(), [true; 2]);
        assert!(marks.show((1..=8).map(|number| (numbered(number), Thing::Instance(1)))));
        assert_eq!(marks.any(), [true, false]);
        assert!(!marks.show((1..=9).map(|number| (numbered(number), Thing::Instance(1)))));
        assert_eq!(marks.snapshot().len(), MOST_KINDS);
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
