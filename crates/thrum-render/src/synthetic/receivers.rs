//! Match traced ambient and Sun visibility to a view. A single trace can
//! serve both effects, and either one can be disabled between frames.

use super::{
    OffscreenTarget, PreparedSynthetic, SceneContext, SyntheticTargetInputs,
    raytrace::{ambient, soft},
};
use crate::{error::RenderError, graph::CompiledPass};

impl OffscreenTarget {
    pub(super) fn share_visibility_history(
        &mut self,
        prepared: &SyntheticTargetInputs,
        first: &Self,
    ) {
        if let Some((((target, first), pipelines), receiver)) = self
            .ambient
            .as_mut()
            .zip(first.ambient.as_ref())
            .zip(prepared.ambient.as_ref())
            .zip(self.ambient_receiver_view.as_ref())
        {
            target.share_history(first, &self.device, pipelines, &self.motion_view, receiver);
        }
        if let Some(((target, source), pipelines)) = self
            .soft_sun
            .as_mut()
            .zip(first.soft_sun.as_ref())
            .zip(prepared.soft_sun.as_ref())
        {
            target.share_history(
                source,
                &self.device,
                pipelines,
                [&self.depth, &self.motion_view],
                &prepared.directional_buffer,
            );
        }
    }
}

impl PreparedSynthetic {
    /// Raw per-receiver ambient ray history from the last submitted frame.
    #[cfg(feature = "creation-counters")]
    #[must_use]
    pub fn ambient_ray_samples_for_probe<'a>(
        &self,
        target: &'a OffscreenTarget,
    ) -> Option<&'a wgpu::Texture> {
        if self.check_owner(target).is_err() {
            return None;
        }
        Some(
            target
                .ambient
                .as_ref()?
                .samples(1 - self.mounted.history.write_side()),
        )
    }

    /// Requested and prepared ambient occlusion, including any fallback reason.
    pub fn ambient_occlusion_selection(&self) -> crate::capabilities::AmbientOcclusionSelection {
        self.ambient_selection
    }
}

impl OffscreenTarget {
    /// The raw disc ray results of this target's last submission.
    #[must_use]
    #[cfg(feature = "creation-counters")]
    pub fn sun_disc_witness(&self) -> Option<&wgpu::Texture> {
        Some(self.soft_sun.as_ref()?.rays())
    }

    /// Soft visibility and its samples for the named retained side.
    #[must_use]
    #[cfg(feature = "creation-counters")]
    pub fn sun_penumbra_textures_for_probe(&self, side: usize) -> Option<[&wgpu::Texture; 2]> {
        self.soft_sun.as_ref()?.retained(side)
    }

    /// Nominal bytes of the soft Sun history shared by a prepared ring.
    #[must_use]
    pub fn sun_penumbra_history_bytes(&self) -> u64 {
        self.soft_sun
            .as_ref()
            .map_or(0, soft::SoftTarget::history_bytes)
    }
}

impl PreparedSynthetic {
    /// Index of the last submitted side in the retained Sun history.
    #[must_use]
    #[cfg(feature = "creation-counters")]
    pub fn sun_penumbra_side_for_probe(&self) -> usize {
        1 - self.mounted.history.write_side()
    }
}

impl SceneContext<'_> {
    pub(super) fn ambient_receiver(&mut self, compiled: &CompiledPass) -> Result<(), RenderError> {
        use super::forward::CameraDraw;
        use crate::graph::{GraphColorAttachment, GraphDepthAttachment};

        let ambient = self
            .prepared
            .mounted
            .ambient
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        if !ambient.enabled() {
            return Ok(());
        }
        let target = self.target;
        let (resource, view) = self
            .graph_ids
            .ambient_receiver
            .as_ref()
            .zip(target.ambient_receiver_view.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        let owners = self.timings.as_ref().map(|_| {
            self.prepared.contribution_owners().resolve_fused(
                crate::timing::FusedPassRole::AmbientReceiver,
                self.prepared.has_synthetic_geometry(),
                false,
                self.contribution.is_some(),
            )
        });
        let mut pass = compiled
            .begin_render_with_owners(
                self.encoder,
                [Some(GraphColorAttachment {
                    resource,
                    range: 0..1,
                    view,
                    clear: wgpu::Color::TRANSPARENT,
                })],
                Some(GraphDepthAttachment {
                    resource: &self.graph_ids.depth,
                    range: 0..1,
                    view: target.forward_depth_for(self.observation.is_some()),
                    clear: 0.0,
                    renewed: false,
                }),
                self.generation,
                self.timings.as_deref_mut(),
                owners.as_ref(),
            )?
            .ok_or(RenderError::GraphPassMismatch)?;
        target.set_drawn_viewport(&mut pass);
        self.prepared.bind_forward(
            &mut pass,
            target,
            &target.view_bind_group,
            self.exposure_side,
            CameraDraw::AmbientReceiver,
        )?;
        self.prepared
            .draw_camera(&mut pass, target, CameraDraw::AmbientReceiver)?;
        if let Some(contribution) = self.contribution.as_deref() {
            contribution.draw_ambient_receivers(&mut pass);
        }
        Ok(())
    }

    pub(super) fn ambient_visibility(
        &mut self,
        stage: ambient::Stage,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let (ambient, target) = self
            .prepared
            .mounted
            .ambient
            .as_ref()
            .zip(self.target.ambient.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        if !ambient.enabled() {
            return Ok(());
        }
        let structure = (stage == ambient::Stage::Trace)
            .then(|| self.prepared.ambient_structure_group())
            .transpose()?;
        ambient.encode(
            target,
            stage,
            1 - self.prepared.mounted.history.write_side(),
            self.target.drawn,
            structure.as_ref(),
            self.recording(compiled),
        )
    }

    pub(super) fn soft_sun(
        &mut self,
        stage: soft::Stage,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let (soft, target) = self
            .prepared
            .mounted
            .soft_sun
            .as_ref()
            .zip(self.target.soft_sun.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        let ambient = (stage == soft::Stage::Trace)
            .then(|| {
                self.prepared
                    .mounted
                    .ambient
                    .as_ref()
                    .zip(self.target.ambient.as_ref())
            })
            .flatten()
            .filter(|(ambient, _)| ambient.enabled());
        if !soft.enabled() {
            return if ambient.is_some() {
                self.ambient_visibility(ambient::Stage::Trace, compiled)
            } else {
                Ok(())
            };
        }
        let structure = (stage == soft::Stage::Trace)
            .then(|| self.prepared.soft_structure_group())
            .transpose()?;
        let read = 1 - self.prepared.mounted.history.write_side();
        soft.encode(
            target,
            stage,
            read,
            self.target.drawn,
            structure.as_ref(),
            ambient.map(|(_, target)| target.trace_group(read)),
            self.recording(compiled),
        )
    }
}

impl SceneContext<'_> {
    pub(super) fn probe_volume(
        &mut self,
        stage: crate::pass_key::stages::ProbeVolumeStage,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let probes = self
            .prepared
            .probe_volume
            .as_deref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let Some(work) = probes.work(stage) else {
            return Ok(());
        };
        let hits = work
            .traces()
            .then(|| self.prepared.ray_hit_radiance_group())
            .transpose()?;
        work.encode(self.exposure_side, hits.as_ref(), self.recording(compiled))
    }
}
