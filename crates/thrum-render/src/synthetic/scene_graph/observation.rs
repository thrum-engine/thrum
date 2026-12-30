//! Forward observation attachment, copy resources and their graph dependencies.
use super::attachment::Attachment;
use crate::features::effect::declaration::EffectGraph;
use crate::graph::ViewAttachments;
use crate::synthetic::{CaptureSource, ForwardObservationMode};
use crate::{
    capabilities::Recipe,
    error::RenderError,
    features::observation::{ForwardObservationPlaneLayout, IDENTITY_FORMAT},
    graph::{
        Access, AccessKind, CompiledGraph, FrameGraph, PassBody, PassScope, PipelineKey,
        ResourceDescriptor, ResourceId, ResourceScope, TextureKind,
    },
    pass_key::{PassKey, PipelineRole},
    render_config::DEPTH_FORMAT,
};
use std::collections::BTreeSet;

/// Whether a separate memoryless day-depth allocation is created for ordinary
/// day frames while night or armed observation uses the stored depth texture.
#[must_use]
pub(in crate::synthetic) fn allocates_separate_day_depth(
    recipe: Recipe,
    has_night: bool,
    armed_observation_depth: bool,
    day_scene: &CompiledGraph,
    day_readback: &CompiledGraph,
    depth: &ResourceId,
) -> bool {
    recipe == Recipe::AppleTile
        && (has_night || armed_observation_depth)
        && day_scene.memoryless_eligible(depth)
        && day_readback.memoryless_eligible(depth)
}

/// Resource requirements shared by the opaque pass and its optional observation.
pub(in crate::synthetic) struct ForwardView {
    pub(in crate::synthetic) extent: [u32; 2],
    pub(in crate::synthetic) source: CaptureSource,
    pub(in crate::synthetic) mode: ForwardObservationMode,
    pub(in crate::synthetic) sampled_depth: bool,
    pub(in crate::synthetic) temporal_inputs: bool,
    pub(in crate::synthetic) native: bool,
}

/// The mode that requested copyable depth also decides which passes read it.
pub(in crate::synthetic) struct ForwardAttachments {
    targets: ViewAttachments,
    extent: [u32; 2],
    mode: ForwardObservationMode,
}

impl ForwardView {
    pub(in crate::synthetic) fn declare(
        self,
        effect_graph: &EffectGraph,
        graph: &mut FrameGraph,
        accesses: &mut Vec<Access>,
    ) -> Result<ForwardAttachments, RenderError> {
        let copied = self.source == CaptureSource::SceneLinear
            || self.native
            || effect_graph.after_opaque.iter().any(|pass| pass.refraction);
        let mut clear = |role: Attachment| role.clear(graph, accesses, self.extent);
        Ok(ForwardAttachments {
            targets: ViewAttachments {
                depth: clear(Attachment::Depth {
                    sampled: self.sampled_depth
                        || effect_graph.after_opaque.iter().any(|pass| pass.depth),
                    copied: self.mode.copies_depth(),
                })?,
                scene: clear(Attachment::Scene { copied })?,
                motion: clear(Attachment::Motion)?,
                reactive: clear(Attachment::Reactive {
                    temporal: self.temporal_inputs,
                })?,
            },
            extent: self.extent,
            mode: self.mode,
        })
    }
}

/// Day and night must resolve the producers that wrote these attachments.
pub(in crate::synthetic) struct ForwardPasses<'a> {
    attachments: &'a ForwardAttachments,
    forward: usize,
    last_opaque: usize,
    identity: Option<ResourceId>,
    copy: Option<usize>,
}

impl ForwardAttachments {
    pub(in crate::synthetic) fn targets(&self) -> &ViewAttachments {
        &self.targets
    }

    pub(in crate::synthetic) fn into_targets(self) -> ViewAttachments {
        self.targets
    }

    fn depth_first(&self) -> [&ResourceId; 4] {
        let ViewAttachments {
            depth,
            scene,
            motion,
            reactive,
        } = &self.targets;
        [depth, scene, motion, reactive]
    }

    pub(in crate::synthetic) fn declare_opaque(
        &self,
        graph: &mut FrameGraph,
        prepared_keys: &mut BTreeSet<PipelineKey>,
        base_key: PipelineKey,
        limits: &wgpu::Limits,
        accesses: Vec<Access>,
    ) -> Result<ForwardPasses<'_>, RenderError> {
        let identity_reads = if self.mode.has_identity() {
            accesses
                .iter()
                .filter(|access| {
                    !matches!(
                        access.kind,
                        AccessKind::AttachmentClear
                            | AccessKind::AttachmentLoad
                            | AccessKind::DepthAttachmentRead
                    )
                })
                .cloned()
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let forward = graph.declare(
            PassKey::Opaque,
            PassBody {
                scope: PassScope::View(1),
                pipeline: Some(base_key),
                accesses,
                external_side_effect: true,
            },
        );
        let (identity, last_opaque) = if self.mode.has_identity() {
            let (identity, pass) = append_forward_identity_pass(
                graph,
                prepared_keys,
                base_key,
                forward,
                self,
                identity_reads,
            )?;
            (Some(identity), pass)
        } else {
            (None, forward)
        };
        let obs_copy = if self.mode.copies_depth() {
            Some(append_forward_observation_copy_pass(
                graph,
                self.extent,
                limits,
                last_opaque,
                &self.targets.depth,
                identity.as_ref(),
            )?)
        } else {
            None
        };

        Ok(ForwardPasses {
            attachments: self,
            forward,
            last_opaque,
            identity,
            copy: obs_copy,
        })
    }
}

impl ForwardPasses<'_> {
    pub(in crate::synthetic) fn forward(&self) -> usize {
        self.forward
    }
    pub(in crate::synthetic) fn last_opaque(&self) -> usize {
        self.last_opaque
    }
    pub(in crate::synthetic) fn copy_pass(&self) -> Option<usize> {
        self.copy
    }
    pub(in crate::synthetic) fn into_identity(self) -> Option<ResourceId> {
        self.identity
    }

    pub(in crate::synthetic) fn resolve_day(
        &self,
        graph: &mut FrameGraph,
    ) -> Result<(), RenderError> {
        if self.identity.is_some() {
            graph.resolve_latest_producers(
                self.last_opaque,
                self.last_opaque + 1,
                &self.attachments.depth_first(),
            )?;
        }
        Ok(())
    }

    pub(in crate::synthetic) fn resolve_night(
        &self,
        graph: &mut FrameGraph,
        stars: Option<usize>,
        consumers: impl IntoIterator<Item = Option<usize>>,
    ) -> Result<(), RenderError> {
        if let (Some(copy), Some(stars_pass)) = (self.copy, stars) {
            graph.dependency(copy, stars_pass)?;
        }
        if self.identity.is_some()
            && let Some(stars_pass) = stars
        {
            let [_, scene, motion, reactive] = self.attachments.depth_first();
            graph.resolve_latest_producers(
                self.last_opaque,
                stars_pass,
                &self.attachments.depth_first(),
            )?;
            for consumer in consumers.into_iter().flatten() {
                graph.replace_producers_if_read(
                    stars_pass,
                    consumer,
                    &[scene, motion, reactive],
                )?;
            }
        }
        Ok(())
    }
}

/// Append the four-target `PassKey::ForwardIdentity` continuation pass after `forward`,
/// loading scene, motion, reactive and depth and clearing only the new `R32Uint` identity target.
fn append_forward_identity_pass(
    graph: &mut FrameGraph,
    prepared_keys: &mut BTreeSet<PipelineKey>,
    base_key: PipelineKey,
    forward: usize,
    attachments: &ForwardAttachments,
    extra_reads: Vec<Access>,
) -> Result<(ResourceId, usize), RenderError> {
    let [depth, scene, motion, reactive] = attachments.depth_first();
    let [width, height] = attachments.extent;
    let identity = graph.resource(
        ResourceDescriptor::Texture {
            dimension: TextureKind::D2,
            width,
            height,
            layers: 1,
            mips: 1,
            samples: 1,
            format: IDENTITY_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        },
        ResourceScope::Transient,
    )?;
    let mut identity_accesses = extra_reads;
    identity_accesses.extend([
        Access {
            view: None,
            resource: depth.clone(),
            range: 0..1,
            kind: AccessKind::AttachmentLoad,
            store: false,
        },
        Access {
            view: None,
            resource: scene.clone(),
            range: 0..1,
            kind: AccessKind::AttachmentLoad,
            store: true,
        },
        Access {
            view: None,
            resource: motion.clone(),
            range: 0..1,
            kind: AccessKind::AttachmentLoad,
            store: true,
        },
        Access {
            view: None,
            resource: reactive.clone(),
            range: 0..1,
            kind: AccessKind::AttachmentLoad,
            store: false,
        },
        Access {
            view: None,
            resource: identity.clone(),
            range: 0..1,
            kind: AccessKind::AttachmentClear,
            store: false,
        },
    ]);
    let key = PipelineRole::ForwardIdentity.key(base_key);
    prepared_keys.insert(key);
    let pass = graph.declare(
        PassKey::ForwardIdentity,
        PassBody {
            scope: PassScope::View(1),
            pipeline: Some(key),
            accesses: identity_accesses,
            external_side_effect: true,
        },
    );
    graph.dependency(forward, pass)?;
    Ok((identity, pass))
}

/// Append `PassKey::ForwardObservationCopy` reading `depth` (and optional `identity`)
/// after `last_opaque` into imported `COPY_DST` staging buffers.
fn append_forward_observation_copy_pass(
    graph: &mut FrameGraph,
    extent: [u32; 2],
    limits: &wgpu::Limits,
    last_opaque: usize,
    depth: &ResourceId,
    identity: Option<&ResourceId>,
) -> Result<usize, RenderError> {
    let layout = ForwardObservationPlaneLayout::new(
        extent,
        [0, 0, extent[0], extent[1]],
        DEPTH_FORMAT,
        limits,
    )
    .map_err(|_| RenderError::TargetExtent)?;
    let depth_dst = graph.resource(
        ResourceDescriptor::Buffer {
            bytes: layout.byte_size,
            usage: wgpu::BufferUsages::COPY_DST,
        },
        ResourceScope::Imported { initialized: false },
    )?;
    let mut copy_accesses = vec![
        Access::new(depth.clone(), 0..1, AccessKind::CopyRead),
        Access::new(depth_dst, 0..layout.byte_size, AccessKind::CopyWrite),
    ];
    if let Some(identity) = identity {
        let identity_dst = graph.resource(
            ResourceDescriptor::Buffer {
                bytes: layout.byte_size,
                usage: wgpu::BufferUsages::COPY_DST,
            },
            ResourceScope::Imported { initialized: false },
        )?;
        copy_accesses.extend([
            Access::new(identity.clone(), 0..1, AccessKind::CopyRead),
            Access::new(identity_dst, 0..layout.byte_size, AccessKind::CopyWrite),
        ]);
    }
    let copy = graph.declare(
        PassKey::ForwardObservationCopy,
        PassBody {
            scope: PassScope::View(1),
            pipeline: None,
            accesses: copy_accesses,
            external_side_effect: true,
        },
    );
    graph.dependency(last_opaque, copy)?;
    Ok(copy)
}
