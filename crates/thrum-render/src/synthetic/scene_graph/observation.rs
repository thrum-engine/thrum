//! Forward observation attachment, copy resources and their graph dependencies.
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

/// Append the four-target `PassKey::ForwardIdentity` continuation pass after `forward`,
/// loading scene, motion, reactive and depth and clearing only the new `R32Uint` identity target.
pub(super) fn append_forward_identity_pass(
    graph: &mut FrameGraph,
    prepared_keys: &mut BTreeSet<PipelineKey>,
    base_key: PipelineKey,
    extent: [u32; 2],
    forward: usize,
    attachments: [&ResourceId; 4],
    extra_reads: Vec<Access>,
) -> Result<(ResourceId, usize), RenderError> {
    let [depth, scene, motion, reactive] = attachments;
    let [width, height] = extent;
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
pub(super) fn append_forward_observation_copy_pass(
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
