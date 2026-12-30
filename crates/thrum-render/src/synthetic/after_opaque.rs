//! Late effects share one refraction source and independently request scene depth.
use super::{RenderError, SyntheticTargetInputs};
use crate::features::effect::EffectResources;
use crate::features::effect::after_opaque::{AfterOpaqueImages, AfterOpaqueKind};
use crate::features::effect::declaration::EffectGraph;
use crate::graph::PassBody;
use crate::graph::{
    Access, AccessKind, FrameGraph, PassScope, PipelineKey, ResourceDescriptor, ResourceId,
    ResourceScope,
};
use crate::pass_key::{ContributionIndex, PassKey, PipelineRole};
use std::collections::BTreeSet;

pub(super) struct LateGraph {
    pub(super) copy: Option<ResourceId>,
    pub(super) images: Vec<Vec<ResourceId>>,
    pub(super) first: Option<usize>,
    pub(super) last: usize,
    pub(super) colour: usize,
    depth: Option<(ResourceId, usize)>,
    colour_targets: [ResourceId; 3],
}
impl LateGraph {
    pub(super) fn depth_producer(&self, fallback: usize) -> usize {
        self.depth
            .as_ref()
            .map_or(fallback, |(_, producer)| *producer)
    }

    pub(super) fn order_consumers(
        &self,
        graph: &mut FrameGraph,
        passes: impl IntoIterator<Item = Option<usize>>,
    ) -> Result<(), RenderError> {
        if self.first.is_some() {
            for pass in passes.into_iter().flatten() {
                graph.dependency(self.last, pass)?;
                if self.colour != self.last {
                    graph.dependency(self.colour, pass)?;
                }
                if let Some((depth, producer)) = &self.depth
                    && *producer != self.last
                    && graph.passes()[pass]
                        .accesses
                        .iter()
                        .any(|access| access.resource == *depth)
                {
                    graph.select_producer(*producer, pass, depth)?;
                    for target in &self.colour_targets {
                        if graph.passes()[pass]
                            .accesses
                            .iter()
                            .any(|access| access.resource == *target)
                        {
                            graph.select_producer(self.colour, pass, target)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl SyntheticTargetInputs {
    pub(super) fn append_after_opaque(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        targets: &crate::graph::ViewAttachments,
        extent: [u32; 2],
        resources: &EffectResources,
        uniforms: &[Access],
        (forward, colour): (usize, usize),
    ) -> Result<LateGraph, RenderError> {
        append_after_opaque_passes(
            &self.effect_graph,
            self.key,
            graph,
            keys,
            targets,
            extent,
            resources,
            uniforms,
            (forward, colour),
        )
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "shared by SyntheticTargetInputs and device-free scene graph tests"
)]
pub(super) fn append_after_opaque_passes(
    effect_graph: &EffectGraph,
    base_key: PipelineKey,
    graph: &mut FrameGraph,
    keys: &mut BTreeSet<PipelineKey>,
    targets: &crate::graph::ViewAttachments,
    extent: [u32; 2],
    resources: &EffectResources,
    uniforms: &[Access],
    (forward, colour): (usize, usize),
) -> Result<LateGraph, RenderError> {
    let crate::graph::ViewAttachments {
        depth,
        scene,
        motion,
        reactive,
    } = targets;
    let refracts = effect_graph.after_opaque.iter().any(|pass| pass.refraction);
    let mut first = None;
    let mut last = colour;
    let mut previous_render = colour;
    let mut depth_writer = forward;
    let copy = if refracts {
        let id = graph.resource(
            ResourceDescriptor::Texture {
                dimension: crate::graph::TextureKind::D2,
                width: extent[0],
                height: extent[1],
                layers: 1,
                mips: 1,
                samples: 1,
                format: super::SCENE_FORMAT,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            },
            ResourceScope::Transient,
        )?;
        let pass = graph.declare(
            PassKey::AfterOpaqueCopy,
            PassBody {
                scope: PassScope::View(1),
                pipeline: None,
                accesses: vec![
                    Access::new(scene.clone(), 0..1, AccessKind::CopyRead),
                    Access::new(id.clone(), 0..1, AccessKind::CopyWrite),
                ],
                external_side_effect: false,
            },
        );
        graph.select_producer(previous_render, pass, scene)?;
        first = Some(pass);
        last = pass;
        Some(id)
    } else {
        None
    };
    let mut images: Vec<Vec<ResourceId>> = Vec::new();
    for (index, declaration) in effect_graph.after_opaque.iter().enumerate() {
        if declaration.kind == AfterOpaqueKind::PreTone {
            images.push(Vec::new());
            continue;
        }
        let slot = ContributionIndex::new(index).ok_or(RenderError::EffectPassCount)?;
        let key = PipelineRole::AfterOpaque(slot).key(base_key);
        keys.insert(key);
        let mut accesses = uniforms.to_vec();
        accesses.extend(resources.accesses(&declaration.accesses));
        if matches!(
            declaration.kind,
            AfterOpaqueKind::Render | AfterOpaqueKind::LitRender
        ) {
            accesses.extend(
                [scene, motion, reactive]
                    .map(|id| Access::new(id.clone(), 0..1, AccessKind::AttachmentLoad)),
            );
        }
        if declaration.depth {
            accesses.push(Access::new(depth.clone(), 0..1, AccessKind::SampledRead));
        }
        if declaration.write_depth {
            accesses.push(Access::new(depth.clone(), 0..1, AccessKind::AttachmentLoad));
        }
        if declaration.refraction {
            accesses.push(Access::new(
                copy.clone().ok_or(RenderError::GraphPassMismatch)?,
                0..1,
                AccessKind::SampledRead,
            ));
        }
        let writes = match declaration.images {
            AfterOpaqueImages::None => Vec::new(),
            AfterOpaqueImages::Capture(formats) => {
                accesses.push(Access::new(scene.clone(), 0..1, AccessKind::SampledRead));
                capture_images(graph, formats, extent, &mut accesses)?
            }
            AfterOpaqueImages::Sample { producer, .. } => {
                accesses.extend(
                    images[producer]
                        .iter()
                        .cloned()
                        .map(|id| Access::new(id, 0..1, AccessKind::SampledRead)),
                );
                Vec::new()
            }
        };
        images.push(writes);
        let pass = graph.declare_named(
            PassKey::AfterOpaque(slot),
            declaration.label(index),
            PassBody {
                scope: PassScope::View(1),
                pipeline: Some(key),
                accesses,
                external_side_effect: true,
            },
        );
        graph.dependency(last, pass)?;
        if matches!(
            declaration.kind,
            AfterOpaqueKind::Render | AfterOpaqueKind::LitRender
        ) {
            for target in [scene, motion, reactive] {
                graph.select_producer(previous_render, pass, target)?;
            }
        } else if matches!(declaration.images, AfterOpaqueImages::Capture(_)) {
            graph.select_producer(previous_render, pass, scene)?;
        }
        if declaration.depth || declaration.write_depth {
            // The preceding colour/compute pass may only have read depth.
            graph.select_producer(depth_writer, pass, depth)?;
            if declaration.write_depth {
                depth_writer = pass;
            }
        }
        first.get_or_insert(pass);
        last = pass;
        if matches!(
            declaration.kind,
            AfterOpaqueKind::Render | AfterOpaqueKind::LitRender
        ) {
            previous_render = pass;
        }
    }
    Ok(LateGraph {
        copy,
        images,
        first,
        last,
        colour: previous_render,
        depth: (depth_writer != forward).then(|| (depth.clone(), depth_writer)),
        colour_targets: [scene.clone(), motion.clone(), reactive.clone()],
    })
}

impl SyntheticTargetInputs {
    pub(super) fn append_pre_tone(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        colour: &ResourceId,
        resources: &EffectResources,
        uniforms: &[Access],
        (mut producer, mut predecessor): (usize, usize),
    ) -> Result<usize, RenderError> {
        for (index, declaration) in self.effect_graph.after_opaque.iter().enumerate() {
            if declaration.kind != AfterOpaqueKind::PreTone {
                continue;
            }
            let slot = ContributionIndex::new(index).ok_or(RenderError::EffectPassCount)?;
            let key = PipelineRole::AfterOpaque(slot).key(self.key);
            keys.insert(key);
            let pass = graph.declare_named(
                PassKey::AfterOpaque(slot),
                format!("effect before tone {index}: {}", declaration.name),
                PassBody {
                    scope: PassScope::View(1),
                    pipeline: Some(key),
                    accesses: uniforms
                        .iter()
                        .cloned()
                        .chain(resources.accesses(&declaration.accesses))
                        .chain([Access::new(
                            colour.clone(),
                            0..1,
                            AccessKind::AttachmentLoad,
                        )])
                        .collect(),
                    external_side_effect: true,
                },
            );
            graph.select_producer(producer, pass, colour)?;
            if predecessor != producer {
                graph.dependency(predecessor, pass)?;
            }
            producer = pass;
            predecessor = pass;
        }
        Ok(producer)
    }
}

fn capture_images(
    graph: &mut FrameGraph,
    formats: &[wgpu::TextureFormat],
    [width, height]: [u32; 2],
    accesses: &mut Vec<Access>,
) -> Result<Vec<ResourceId>, RenderError> {
    formats
        .iter()
        .map(|&format| {
            let id = graph.resource(
                ResourceDescriptor::Texture {
                    dimension: crate::graph::TextureKind::D2,
                    width,
                    height,
                    layers: 1,
                    mips: 1,
                    samples: 1,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::STORAGE_BINDING,
                },
                ResourceScope::Transient,
            )?;
            accesses.push(Access::new(id.clone(), 0..1, AccessKind::StorageWrite));
            Ok(id)
        })
        .collect()
}
