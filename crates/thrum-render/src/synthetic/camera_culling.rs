//! Camera culling glue between the prepared synthetic scene and the private
//! GPU visibility module: graph declarations, the compute records, the opaque
//! draws and the forward view-group binding of the compacted lists.
//!
//! Occlusion declares four passes before `synthetic forward opaque`: the
//! prepass list, `camera depth prepass` (last frame's visible set, depth
//! only, into a private target), the pyramid of that depth, and the final
//! cull. The forward pass is unchanged from Frustum's except that it draws
//! the final list, so atmosphere, the list in slot order into cleared depth,
//! then any contribution draw exactly as in Direct.

use crate::graph::PassBody;
use crate::pass_key::{PassKey, PipelineRole};
use crate::timing::GpuTimings;
use std::collections::BTreeSet;

use super::forward::CameraDraw;
use super::mesh_arena::MeshArena;
use super::mesh_route::BucketRoute;
use super::recording::PassRecording;
use super::{
    CompiledPass, DEPTH_FORMAT, OffscreenTarget, PreparedSynthetic, RenderError,
    SYNTHETIC_REVISION, SceneContext, VIEW_BYTES, history_gpu,
};
use crate::capabilities::culling::CullMode;
use crate::graph::{
    Access, AccessKind, FrameGraph, GraphError, PassScope, PipelineKey, ResourceDescriptor,
    ResourceId, ResourceScope,
};

use crate::visibility::{
    MeshRecord, OcclusionTarget, VisibilityIds, VisibilityPrepared, VisibilityTarget,
};
mod prepass;
pub(crate) use prepass::DEPTH_PREPASS_PASS;
pub(super) use prepass::{PrepassCulling, prepass_view_group};
pub use stats::{CountedFrame, CullingCounts};
pub(super) use stats::{CountedSun, CullingStats};

/// What the scene graph needs back from camera culling's declarations.
pub(super) struct CameraGraph {
    /// Argument buffers whose counts the stats copy reads: the drawn list
    /// first, then Occlusion's prepass list.
    pub(super) stats: Vec<ResourceId>,
    /// Occlusion only: the private prepass depth target.
    pub(super) prepass_depth: Option<ResourceId>,
}

/// Visibility pipelines for this scene's slot capacity: over the cube mesh
/// row for the legacy route, or member-indexed over the arena's rows for
/// the bucket route.
pub(super) fn prepare(
    device: &crate::device::PipelineDevice,
    queue: &wgpu::Queue,
    generation: u64,
    mode: CullMode,
    (capacity, active): (u32, u32),
    route: Option<&BucketRoute>,
    arena: &MeshArena,
) -> Result<Option<VisibilityPrepared>, RenderError> {
    if mode == CullMode::Direct {
        return Ok(None);
    }
    let key = PipelineKey {
        device_generation: generation,
        revision: SYNTHETIC_REVISION,
        role: PipelineRole::CameraVisibility.value(),
    };
    let Some(route) = route else {
        let row = arena
            .row(super::mesh_arena::MeshId::CUBE)
            .ok_or(RenderError::MissingMeshRow)?;
        // The legacy forward pass binds only the selected cube row’s index slice.
        let mesh = MeshRecord {
            first_index: 0,
            ..row.visibility_record().map_err(RenderError::Arena)?
        };
        return Ok(Some(VisibilityPrepared::new(
            device,
            queue,
            key,
            capacity,
            &[mesh],
            active,
            mode,
        )));
    };
    let meshes = arena.visibility_records().map_err(RenderError::Arena)?;
    let mut prepared = VisibilityPrepared::new_members(
        device,
        queue,
        key,
        (capacity, active),
        &meshes,
        route.shape()?,
        mode,
    );
    prepared.set_member_counts(route.counts());
    Ok(Some(prepared))
}

impl super::SyntheticTargetInputs {
    /// Culled modes: declare the visibility passes and the forward reads of
    /// the drawn list (storage) and its arguments (indirect). Frustum
    /// declares one compute pass. Occlusion declares the prepass list, the
    /// depth prepass into a private `extent` target, the pyramid and the
    /// final cull, whose list the forward pass reads.
    pub(super) fn append_camera_visibility(
        &self,
        graph: &mut FrameGraph,
        (view, instance, mesh, route): (ResourceId, &ResourceId, &[Access], &[Access]),
        extent: [u32; 2],
        accesses: &mut Vec<Access>,
        keys: &mut BTreeSet<PipelineKey>,
    ) -> Result<CameraGraph, GraphError> {
        let Some(prepared) = &self.visibility else {
            return Ok(CameraGraph {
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
        list_inputs.extend_from_slice(route);
        let first = prepared.append_graph(graph, list_inputs)?;
        keys.insert(prepared.key());
        if prepared.mode() != CullMode::Occlusion {
            accesses.extend(list_reads(prepared, &first));
            return Ok(CameraGraph {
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
        prepass.extend_from_slice(mesh);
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
        final_reads.extend_from_slice(route);
        let last = prepared.append_final_graph(graph, final_reads, &first, &depth, extent)?;
        keys.extend([
            prepared.final_key(),
            prepared.pyramid_key(),
            self.depth_prepass_key(),
        ]);
        accesses.extend(list_reads(prepared, &last));
        Ok(CameraGraph {
            stats: vec![last.args, first.args],
            prepass_depth: Some(depth),
        })
    }

    pub(super) fn depth_prepass_key(&self) -> PipelineKey {
        PipelineRole::DepthPrepass.key(self.key)
    }
}

impl PreparedSynthetic {
    pub(super) fn draw_camera(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &OffscreenTarget,
        draw: CameraDraw,
    ) -> Result<(), RenderError> {
        let indirect = target
            .visibility
            .as_ref()
            .filter(|_| self.visibility.is_some())
            .map(VisibilityTarget::args);
        self.draw_camera_rows(
            pass,
            target.frame_revision,
            &target.view_bind_group,
            indirect,
            draw,
        )
    }

    /// The prepass, final colour and ambient receiver must agree on geometry.
    fn draw_camera_rows(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        revision: u64,
        group: &wgpu::BindGroup,
        indirect: Option<&wgpu::Buffer>,
        draw: CameraDraw,
    ) -> Result<(), RenderError> {
        if let Some(route) = &self.bucket_route {
            let view_offset = self.view_stride * u32::from(revision & 1 != 0);
            let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
            let orthographic = matches!(view.projection(), super::Projection::OrthographicFixture);
            return route.draw(
                pass,
                (group, view_offset),
                &self.mesh_arena,
                orthographic,
                indirect,
                draw,
                draw != CameraDraw::Depth && self.draws_dry_material(),
                self.row_materials
                    .as_ref()
                    .map(|rows| (rows, &self.materials)),
            );
        }
        match indirect {
            Some(args) => pass.draw_indexed_indirect(args, 0),
            None => {
                for rows in self.instance_upload.draw_ranges() {
                    pass.draw_indexed(
                        0..self.cube_draw.0.end - self.cube_draw.0.start,
                        self.cube_draw.1,
                        rows,
                    );
                }
            }
        }
        Ok(())
    }
}

impl super::SyntheticTargetInputs {
    /// The drawn list's target (frustum, or Occlusion's final cull), and
    /// Occlusion's prepass list over the pyramid of the private
    /// `prepass_depth`.
    pub(super) fn camera_visibility_target(
        &self,
        device: &wgpu::Device,
        prepass_depth: Option<&wgpu::TextureView>,
        extent: [u32; 2],
    ) -> (Option<VisibilityTarget>, Option<OcclusionTarget>) {
        let Some(prepared) = &self.visibility else {
            return (None, None);
        };
        let inputs = (
            &self.view_buffer,
            &self.instance_buffer,
            &self.history_serials,
        );
        let members = self
            .bucket_route
            .as_ref()
            .map(super::mesh_route::TargetMembers::member_inputs);
        let occlusion = prepass_depth.and_then(|depth| {
            prepared.occlusion_target(device, inputs.0, inputs.1, inputs.2, depth, extent, members)
        });
        if let Some((last, prepass)) = occlusion {
            return (Some(last), Some(prepass));
        }
        (Some(prepared.member_target(device, inputs, members)), None)
    }
}

impl PreparedSynthetic {
    /// Occlusion only: the prepass list draws depth only into the private
    /// target, with the forward vertex entry, primitive state, two-sided
    /// choice, bindings and indices, so its depth equals what the forward
    /// pass writes for the same slots.
    fn encode_depth_prepass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        graph_ids: &super::TargetResources,
        compiled: &CompiledPass,
        timings: Option<&mut GpuTimings>,
        exposure_side: usize,
    ) -> Result<(), RenderError> {
        let prepass = target
            .occlusion
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let resource = graph_ids
            .prepass_depth
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let recording = PassRecording::new(compiled, encoder, self.key.device_generation, timings);
        let mut pass = prepass.begin(recording, resource)?;
        target.set_drawn_viewport(&mut pass);
        self.bind_forward(
            &mut pass,
            target,
            prepass.group(),
            exposure_side,
            CameraDraw::Depth,
        )?;
        self.draw_camera_rows(
            &mut pass,
            target.frame_revision,
            prepass.group(),
            Some(prepass.visible().args()),
            CameraDraw::Depth,
        )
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

impl SceneContext<'_> {
    /// The frustum list, or Occlusion's prepass list.
    pub(super) fn visibility(&mut self, pass: &CompiledPass) -> Result<(), RenderError> {
        let frame_target = self.target;
        let target = match &frame_target.occlusion {
            Some(prepass) => prepass.visible(),
            None => frame_target
                .visibility
                .as_ref()
                .ok_or(RenderError::GraphPassMismatch)?,
        };
        self.record_phase(target, pass)
    }

    /// Occlusion's final cull, whose list the forward pass draws.
    pub(super) fn final_visibility(&mut self, pass: &CompiledPass) -> Result<(), RenderError> {
        let frame_target = self.target;
        if frame_target.occlusion.is_none() {
            return Err(RenderError::GraphPassMismatch);
        }
        let target = frame_target
            .visibility
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        self.record_phase(target, pass)
    }

    fn record_phase(
        &mut self,
        target: &VisibilityTarget,
        pass: &CompiledPass,
    ) -> Result<(), RenderError> {
        let prepared = self
            .prepared
            .visibility
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let view_offset =
            self.prepared.view_stride * u32::from(self.target.frame_revision & 1 != 0);
        let encoded = prepared.encode_phase(
            self.encoder,
            target,
            // The transform history's write side: only a committed display
            // frame flips it, so captures leave the displayed bits alone.
            self.exposure_side,
            (view_offset, self.generation),
            pass,
            self.timings.as_deref_mut(),
        )?;
        encoded.then_some(()).ok_or(RenderError::GraphPassMismatch)
    }

    /// The pyramid of the prepass depth, which only the final cull reads.
    pub(super) fn depth_pyramid(&mut self, pass: &CompiledPass) -> Result<(), RenderError> {
        let (Some(prepared), Some(prepass)) = (&self.prepared.visibility, &self.target.occlusion)
        else {
            return Err(RenderError::GraphPassMismatch);
        };
        let encoded = prepared.encode_pyramid(
            self.encoder,
            prepass.pyramid(),
            self.generation,
            pass,
            self.timings.as_deref_mut(),
        )?;
        encoded.then_some(()).ok_or(RenderError::GraphPassMismatch)
    }

    pub(super) fn depth_prepass(&mut self, pass: &CompiledPass) -> Result<(), RenderError> {
        self.prepared.encode_depth_prepass(
            self.encoder,
            self.target,
            self.graph_ids,
            pass,
            self.timings.as_deref_mut(),
            self.exposure_side,
        )
    }
}

impl PreparedSynthetic {
    /// Record, submit and map one frame with its culling counts, in the order
    /// `RenderWorld` uses: arm the count copy, encode the scene (closing the
    /// timestamp batch when `timings` is given), submit, then map with this
    /// prepared scene's mode and active prefix. Call after `update_frame`
    /// and commit the view afterwards, as for `encode`.
    /// # Errors
    /// Returns encoding and timestamp errors before anything is submitted.
    pub fn submit_counted<'target>(
        &self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        generation: u64,
        target: &'target mut OffscreenTarget,
        mut timings: Option<&mut GpuTimings>,
    ) -> Result<CountedFrame<'target>, RenderError> {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("counted synthetic frame"),
        });
        target.arm_culling_stats(true);
        self.encode(&mut encoder, generation, target, timings.as_deref_mut())?;
        if let Some(timings) = timings {
            timings
                .finish_render(generation, &encoder)
                .map_err(RenderError::Timing)?;
        }
        let submission = queue.submit([encoder.finish()]);
        target.map_culling_stats(self);
        Ok(CountedFrame::new(target.culling_stats.as_mut(), submission))
    }
}

impl SceneContext<'_> {
    /// Copy each list's instance count into the slot's count buffer.
    pub(in crate::synthetic) fn culling_stats(&mut self) -> Result<(), RenderError> {
        let target = self.target;
        let (Some(stats), Some(drawn)) = (&target.culling_stats, &target.visibility) else {
            return Err(RenderError::GraphPassMismatch);
        };
        let prepass = target.occlusion.as_ref().map(PrepassCulling::visible);
        let casters = self
            .prepared
            .caster_culling
            .as_ref()
            .map(|(culling, _)| culling);
        stats.copy(self.encoder, drawn, prepass, casters);
        Ok(())
    }
}

impl OffscreenTarget {
    /// Before the host encodes this slot: arm the count copy unless the
    /// buffer is still mapping. Either way the earlier frame's metadata is
    /// forgotten, so a mapping that settles later is reaped without being
    /// attributed to this frame. A count the last frame left untaken is
    /// discarded and unmapped.
    /// `requested` false arms nothing: the frame records no count copy or map.
    pub(crate) fn arm_culling_stats(&mut self, requested: bool) {
        if let Some(stats) = &mut self.culling_stats {
            stats.arm(requested);
        }
    }

    /// This frame copies its draw counts and will map them after submission.
    #[must_use]
    pub fn culling_stats_armed(&self) -> bool {
        self.culling_stats.as_ref().is_some_and(CullingStats::armed)
    }

    /// After the host submits this slot: map an armed frame's count,
    /// recording its mode, active prefix and how many argument records it wrote.
    /// Nothing waits on the mapping.
    pub(crate) fn map_culling_stats(&mut self, scene: &PreparedSynthetic) {
        if let Some(stats) = &mut self.culling_stats {
            stats.map(
                scene.camera_culling(),
                scene.active_instance_count(),
                scene
                    .visibility
                    .as_ref()
                    .map_or(0, VisibilityPrepared::live_records),
                scene.shadow.as_ref(),
            );
        }
    }

    /// The submitted frame's counts if its mapping has settled, unmapping
    /// the buffer. `None` for Direct, a failed mapping, a mapping still
    /// pending (left for the next arm), and an unarmed frame, which reaps
    /// an earlier frame's settled mapping without reporting it.
    pub(crate) fn take_culling_counts(&mut self) -> Option<CullingCounts> {
        self.culling_stats.as_mut()?.take()
    }
}

mod stats;
#[cfg(test)]
pub(crate) mod tests;
