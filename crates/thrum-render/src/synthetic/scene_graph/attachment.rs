//! Allocate a cleared view attachment with the format and lifetime its readers need.
use crate::{
    error::RenderError,
    graph::{
        Access, AccessKind, FrameGraph, ResourceDescriptor, ResourceId, ResourceScope, TextureKind,
    },
    synthetic::{
        DEPTH_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT, SCENE_FORMAT,
        raytrace::ambient::RECEIVER_FORMAT,
    },
};
use wgpu::TextureUsages as Usage;

#[derive(Clone, Copy)]
pub(super) enum Attachment {
    Depth { sampled: bool, copied: bool },
    Scene { copied: bool },
    Motion,
    Reactive { temporal: bool },
    AmbientReceiver,
}

impl Attachment {
    pub(super) fn clear(
        self,
        graph: &mut FrameGraph,
        accesses: &mut Vec<Access>,
        [width, height]: [u32; 2],
    ) -> Result<ResourceId, RenderError> {
        let mut usage = Usage::RENDER_ATTACHMENT;
        let format = match self {
            Self::Depth { sampled, copied } => {
                if sampled {
                    usage |= Usage::TEXTURE_BINDING;
                }
                if copied {
                    usage |= Usage::COPY_SRC;
                }
                DEPTH_FORMAT
            }
            Self::Scene { copied } => {
                usage |= Usage::TEXTURE_BINDING;
                if copied {
                    usage |= Usage::COPY_SRC;
                }
                SCENE_FORMAT
            }
            Self::Motion => {
                usage |= Usage::TEXTURE_BINDING | Usage::COPY_SRC;
                MOTION_FORMAT
            }
            Self::Reactive { temporal } => {
                if temporal {
                    usage |= Usage::TEXTURE_BINDING | Usage::COPY_SRC;
                }
                REACTIVE_FORMAT
            }
            Self::AmbientReceiver => {
                usage |= Usage::TEXTURE_BINDING;
                RECEIVER_FORMAT
            }
        };
        let resource = graph.resource(
            ResourceDescriptor::Texture {
                dimension: TextureKind::D2,
                width,
                height,
                layers: 1,
                mips: 1,
                samples: 1,
                format,
                usage,
            },
            ResourceScope::Transient,
        )?;
        accesses.push(Access {
            view: None,
            resource: resource.clone(),
            range: 0..1,
            kind: AccessKind::AttachmentClear,
            store: !matches!(self, Self::Depth { .. } | Self::Reactive { .. }),
        });
        Ok(resource)
    }
}
