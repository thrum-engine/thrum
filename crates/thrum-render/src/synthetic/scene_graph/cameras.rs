//! Main camera visibility and secondary view declarations. The graph
//! orders each view's list before its draws and the primary consumers.
use super::geometry::GeometryReads;
use crate::{
    capabilities::culling::CullMode,
    error::RenderError,
    graph::{
        Access, AccessKind, FrameGraph, GraphError, PassBody, PassScope, PipelineKey,
        ResourceDescriptor, ResourceId, ResourceScope,
    },
    pass_key::{PassKey, PipelineRole},
    render_config::DEPTH_FORMAT,
    synthetic::{SyntheticTargetInputs, VIEW_BYTES, exposure, history_gpu, secondary::Resources},
    visibility::{VisibilityIds, VisibilityPrepared},
};
use std::collections::BTreeSet;

/// What the scene graph needs back from camera culling's declarations.
pub(super) struct CameraGraph {
    /// Only draws made with this camera's visible list read its indices and arguments.
    pub(super) draw: Option<[Access; 2]>,
    /// Argument buffers whose counts the stats copy reads: the drawn list
    /// first, then Occlusion's prepass list.
    pub(super) stats: Vec<ResourceId>,
    /// Occlusion only: the private prepass depth target.
    pub(super) prepass_depth: Option<ResourceId>,
}

impl SyntheticTargetInputs {
    /// Culled modes: declare the visibility passes and the forward reads of
    /// the drawn list (storage) and its arguments (indirect). Frustum
    /// declares one compute pass. Occlusion declares the prepass list, the
    /// depth prepass into a private `extent` target, the pyramid and the
    /// final cull, whose list the forward pass reads.
    pub(super) fn append_camera_visibility(
        &self,
        graph: &mut FrameGraph,
        view: ResourceId,
        instance: &ResourceId,
        geometry: &GeometryReads,
        extent: [u32; 2],
        keys: &mut BTreeSet<PipelineKey>,
    ) -> Result<CameraGraph, GraphError> {
        let Some(prepared) = &self.visibility else {
            return Ok(CameraGraph {
                draw: None,
                stats: Vec::new(),
                prepass_depth: None,
            });
        };
        // The cull reads the same submitted-history serials as the forward
        // vertex stage (presentation alpha) through its own uniform binding.
        let serials = graph.resource(
            ResourceDescriptor::Buffer {
                bytes: history_gpu::SERIAL_BYTES,
                usage: wgpu::BufferUsages::UNIFORM,
            },
            ResourceScope::Imported { initialized: true },
        )?;
        let reads = vec![
            Access::new(view, 0..VIEW_BYTES as u64, AccessKind::UniformRead),
            Access::new(
                instance.clone(),
                0..self.instance_bytes,
                AccessKind::StorageRead,
            ),
            Access::new(
                serials,
                0..history_gpu::SERIAL_BYTES,
                AccessKind::UniformRead,
            ),
        ];
        let mut list_inputs = reads.clone();
        list_inputs.extend(geometry.compaction().cloned());
        let first = prepared.append_graph(graph, list_inputs)?;
        keys.insert(prepared.key());
        if prepared.mode() != CullMode::Occlusion {
            return Ok(CameraGraph {
                draw: Some(list_reads(prepared, &first)),
                stats: vec![first.args],
                prepass_depth: None,
            });
        }
        let depth = graph.resource(
            ResourceDescriptor::Texture {
                dimension: crate::graph::TextureKind::D2,
                width: extent[0],
                height: extent[1],
                layers: 1,
                mips: 1,
                samples: 1,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
            },
            ResourceScope::Transient,
        )?;
        let mut prepass = reads.clone();
        prepass.extend(list_reads(prepared, &first));
        prepass.extend_from_slice(geometry.mesh());
        prepass.push(Access::new(
            depth.clone(),
            0..1,
            AccessKind::AttachmentClear,
        ));
        graph.declare(
            PassKey::DepthPrepass,
            PassBody {
                scope: PassScope::View(1),
                pipeline: Some(self.depth_prepass_key()),
                accesses: prepass,
                external_side_effect: false,
            },
        );
        let mut final_reads = reads;
        final_reads.extend(geometry.compaction().cloned());
        let last = prepared.append_final_graph(graph, final_reads, &first, &depth, extent)?;
        keys.extend([
            prepared.final_key(),
            prepared.pyramid_key(),
            self.depth_prepass_key(),
        ]);
        Ok(CameraGraph {
            draw: Some(list_reads(prepared, &last)),
            stats: vec![last.args, first.args],
            prepass_depth: Some(depth),
        })
    }

    pub(super) fn depth_prepass_key(&self) -> PipelineKey {
        PipelineRole::DepthPrepass.key(self.key)
    }
}

fn list_reads(prepared: &VisibilityPrepared, ids: &VisibilityIds) -> [Access; 2] {
    [
        Access::new(
            ids.visible.clone(),
            0..prepared.visible_bytes(),
            AccessKind::StorageRead,
        ),
        Access::new(
            ids.args.clone(),
            0..prepared.args_bytes(),
            AccessKind::IndirectRead,
        ),
    ]
}

impl SyntheticTargetInputs {
    pub(super) fn append_secondary_views(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        shared: &[Access],
        makers: Option<&super::super::surfaces::Draws<'_>>,
    ) -> Result<(Vec<Resources>, Vec<Access>), RenderError> {
        let mut resources = Vec::with_capacity(self.secondary.len());
        let mut reads = Vec::with_capacity(self.secondary.len() * 3);
        for (index, slot) in self.secondary.iter().enumerate() {
            let (ids, mut inputs) =
                slot.append(graph, keys, shared, makers, index, self.visibility.as_ref())?;
            resources.push(ids);
            reads.append(&mut inputs);
        }
        Ok((resources, reads))
    }

    pub(super) fn secondary_inputs(
        &self,
        accesses: &[Access],
        geometry: &GeometryReads,
    ) -> Vec<Access> {
        if self.secondary.is_empty() {
            return Vec::new();
        }
        let mut inputs = accesses.to_vec();
        if self.visibility.is_some() {
            inputs.extend(geometry.compaction().cloned());
        }
        inputs
    }

    pub(super) fn append_secondary_consumers(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        (mut shared, makers): (Vec<Access>, Option<&super::super::surfaces::Draws<'_>>),
        exposure: &ResourceId,
        opaque: &mut Vec<Access>,
        late: &mut Vec<Access>,
    ) -> Result<Vec<Resources>, RenderError> {
        if self.secondary.is_empty() {
            return Ok(Vec::new());
        }
        shared.push(Access::new(
            exposure.clone(),
            0..exposure::SAMPLE_BYTES,
            AccessKind::UniformRead,
        ));
        let (resources, reads) = self.append_secondary_views(graph, keys, &shared, makers)?;
        opaque.extend_from_slice(&reads);
        late.extend(reads);
        Ok(resources)
    }
}
