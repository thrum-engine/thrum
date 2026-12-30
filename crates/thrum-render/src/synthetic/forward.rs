//! Recording of the opaque forward pass: atmosphere, the camera draw and a
//! contribution, and the pipeline choice and bindings Occlusion's depth
//! prepass shares with it.

use super::{mesh_arena::MeshId, view_uniform::ViewBinding};
pub(super) mod bindings;
pub(super) use bindings::{CameraDraw, Weather, view_entries};
pub(super) mod cache;
mod light;
mod lighting;
use super::{
    CompiledPass, FeatureEntry, GpuTimings, GraphColorAttachment, GraphDepthAttachment,
    OffscreenTarget, PreparedSynthetic, Projection, RenderError, TargetResources,
};
pub(super) use light::{AerialBindings, LightBindings};

impl PreparedSynthetic {
    pub(super) fn draws_dry_material(&self) -> bool {
        self.wetness.as_ref().is_some_and(|field| !field.active())
    }

    pub(super) fn encode_opaque(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        graph_ids: &TargetResources,
        compiled: &CompiledPass,
        timings: Option<&mut GpuTimings>,
        contribution: Option<&dyn FeatureEntry>,
        exposure_side: usize,
        observing_depth: bool,
        defer_contribution_to_identity: bool,
    ) -> Result<(), RenderError> {
        let owners = timings.as_ref().map(|_| {
            self.contribution_owners.resolve_fused(
                crate::timing::FusedPassRole::Opaque,
                self.has_synthetic_geometry(),
                self.atmosphere.is_some(),
                contribution.is_some() && !defer_contribution_to_identity,
            )
        });
        let mut pass = self.begin_forward(
            encoder,
            target,
            graph_ids,
            compiled,
            timings,
            owners.as_ref(),
            observing_depth,
        )?;
        target.set_drawn_viewport(&mut pass);
        if let Some(atmosphere) = self.atmosphere.as_ref() {
            atmosphere.draw(&mut pass, exposure_side, &target.draws);
        }
        self.bind_forward(
            &mut pass,
            target,
            &target.view_bind_group,
            exposure_side,
            CameraDraw::Forward,
        )?;
        self.draw_camera(&mut pass, target, CameraDraw::Forward)?;
        if let Some(feature) = contribution
            && feature.shades()
        {
            self.light_shaded(
                &mut pass,
                target,
                &target.view_bind_group,
                exposure_side,
                false,
            )?;
            // A contribution draws with the scene's own groups.
            self.bind_forward_groups(&mut pass, target, &target.view_bind_group, exposure_side)?;
        }
        if !defer_contribution_to_identity && let Some(contribution) = contribution {
            contribution.draw(&mut pass);
        }
        Ok(())
    }

    /// Four-target continuation pass that loads sky and built-in geometry colour/depth
    /// and clears the `R32Uint` identity target to zero before drawing participating
    /// contributions once in place of their ordinary draw.
    pub(super) fn encode_forward_identity(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        graph_ids: &TargetResources,
        compiled: &CompiledPass,
        timings: Option<&mut GpuTimings>,
        contribution: Option<&dyn FeatureEntry>,
        exposure_side: usize,
    ) -> Result<(), RenderError> {
        let mut pass =
            self.begin_forward_identity(encoder, target, graph_ids, compiled, timings)?;
        target.set_drawn_viewport(&mut pass);
        self.bind_forward_groups(&mut pass, target, &target.view_bind_group, exposure_side)?;
        if let Some(contribution) = contribution {
            contribution.draw_with_identity(&mut pass);
        }
        Ok(())
    }

    /// The forward attachments, cleared.
    pub(super) fn begin_forward<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        graph_ids: &TargetResources,
        compiled: &CompiledPass,
        timings: Option<&mut GpuTimings>,
        owners: Option<&crate::timing::PassOwners>,
        observing_depth: bool,
    ) -> Result<wgpu::RenderPass<'e>, RenderError> {
        let colour = [
            Some(GraphColorAttachment {
                resource: &graph_ids.scene,
                range: 0..1,
                view: &target.scene_view,
                clear: self.background,
            }),
            Some(GraphColorAttachment {
                resource: &graph_ids.motion,
                range: 0..1,
                view: &target.motion_view,
                clear: wgpu::Color::TRANSPARENT,
            }),
            Some(GraphColorAttachment {
                resource: &graph_ids.reactive,
                range: 0..1,
                view: &target.reactive_view,
                clear: wgpu::Color::TRANSPARENT,
            }),
        ];
        let depth = Some(GraphDepthAttachment {
            resource: &graph_ids.depth,
            range: 0..1,
            view: target.forward_depth_for(observing_depth),
            clear: 0.0,
            renewed: false,
        });
        let pass = compiled.begin_render_with_owners(
            encoder,
            colour,
            depth,
            self.key.device_generation,
            timings,
            owners,
        )?;
        pass.ok_or(RenderError::GraphPassMismatch)
    }

    /// Four-target continuation: loads scene, motion, reactive and stored depth,
    /// and clears the `R32Uint` identity attachment to zero.
    fn begin_forward_identity<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        graph_ids: &TargetResources,
        compiled: &CompiledPass,
        timings: Option<&mut GpuTimings>,
    ) -> Result<wgpu::RenderPass<'e>, RenderError> {
        let identity_id = graph_ids
            .identity
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let identity_view = target
            .identity_view()
            .ok_or(RenderError::GraphPassMismatch)?;
        let colour = [
            Some(GraphColorAttachment {
                resource: &graph_ids.scene,
                range: 0..1,
                view: &target.scene_view,
                clear: self.background,
            }),
            Some(GraphColorAttachment {
                resource: &graph_ids.motion,
                range: 0..1,
                view: &target.motion_view,
                clear: wgpu::Color::TRANSPARENT,
            }),
            Some(GraphColorAttachment {
                resource: &graph_ids.reactive,
                range: 0..1,
                view: &target.reactive_view,
                clear: wgpu::Color::TRANSPARENT,
            }),
            Some(GraphColorAttachment {
                resource: identity_id,
                range: 0..1,
                view: identity_view,
                clear: wgpu::Color::TRANSPARENT,
            }),
        ];
        let depth = Some(GraphDepthAttachment {
            resource: &graph_ids.depth,
            range: 0..1,
            view: target.forward_depth_for(true),
            clear: 0.0,
            renewed: false,
        });
        let pass =
            compiled.begin_render(encoder, colour, depth, self.key.device_generation, timings)?;
        pass.ok_or(RenderError::GraphPassMismatch)
    }

    pub(super) fn view_binding<'a>(
        &self,
        target: &OffscreenTarget,
        group: &'a wgpu::BindGroup,
    ) -> ViewBinding<'a> {
        ViewBinding::new(
            group,
            self.view_uniform.offset(target.frame_revision),
            self.bucket_route.is_some(),
        )
    }

    pub(super) fn bind_view(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &OffscreenTarget,
        group: &wgpu::BindGroup,
    ) {
        self.view_binding(target, group).render(pass, 0);
    }

    /// Bind groups 0, 1, 2 and 3 matching the forward opaque pass.
    fn bind_forward_groups(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &OffscreenTarget,
        view_group: &wgpu::BindGroup,
        exposure_side: usize,
    ) -> Result<(), RenderError> {
        self.bind_view(pass, target, view_group);
        self.bind_forward_lighting(pass, target, exposure_side)?;
        pass.set_bind_group(2, &self.materials, &[]);
        pass.set_bind_group(3, self.history.read_group(), &[]);
        Ok(())
    }

    /// Bind the selected camera pipeline and its view, geometry and scene groups.
    pub(super) fn bind_forward(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &OffscreenTarget,
        view_group: &wgpu::BindGroup,
        exposure_side: usize,
        draw: CameraDraw,
    ) -> Result<(), RenderError> {
        let two_sided = usize::from(self.instance_upload.two_sided_count() != 0);
        let pipeline = match draw {
            CameraDraw::Depth => &self
                .depth_prepass
                .as_ref()
                .ok_or(RenderError::GraphPassMismatch)?[two_sided],
            CameraDraw::AmbientReceiver => &self
                .ambient_receiver_pipelines
                .as_ref()
                .ok_or(RenderError::GraphPassMismatch)?[two_sided],
            CameraDraw::Forward if self.draws_dry_material() => &self
                .dry_pipelines
                .as_ref()
                .ok_or(RenderError::GraphPassMismatch)?[two_sided],
            CameraDraw::Forward if two_sided == 0 => &self.pipeline,
            CameraDraw::Forward => &self.pipeline_two_sided,
        };
        pass.set_pipeline(pipeline);
        self.bind_view(pass, target, view_group);
        if draw == CameraDraw::Depth {
            pass.set_bind_group(1, &self.light[exposure_side], &[]);
        } else {
            self.bind_forward_lighting(pass, target, exposure_side)?;
        }
        pass.set_bind_group(2, &self.materials, &[]);
        pass.set_bind_group(3, self.history.read_group(), &[]);
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        // The orthographic diagnostic keeps world XY as clip XY while its
        // camera looks from -Z, so it draws the cube's reversed winding. Both
        // rows share the cube's vertices; only the index range differs.
        let mesh = if matches!(view.projection(), Projection::OrthographicFixture) {
            MeshId::CUBE_REVERSED
        } else {
            MeshId::CUBE
        };
        let row = self
            .mesh_arena
            .row(mesh)
            .ok_or(RenderError::GraphPassMismatch)?;
        let buffers = self
            .mesh_arena
            .buffers()
            .ok_or(RenderError::GraphPassMismatch)?;
        pass.set_index_buffer(
            buffers.indices.slice(row.index_bytes()),
            wgpu::IndexFormat::Uint32,
        );
        Ok(())
    }

    pub(super) fn bind_forward_lighting(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &OffscreenTarget,
        exposure_side: usize,
    ) -> Result<(), RenderError> {
        if self.uses_shadow_rays()
            || self.lamp_shadows.is_some()
            || self.ambient.is_some()
            || self.screen_occlusion.is_some()
            || self.probe_volume.is_some()
            || self.screen_reflection.is_some()
        {
            pass.set_bind_group(1, &self.ray_light_group(exposure_side, target)?, &[]);
        } else {
            pass.set_bind_group(1, &self.light[exposure_side], &[]);
        }
        Ok(())
    }
}

impl OffscreenTarget {
    pub(super) fn forward_depth_for(&self, observing_depth: bool) -> &wgpu::TextureView {
        self.day_depth
            .as_ref()
            .filter(|_| !self.draw_stars && !observing_depth)
            .map_or(&self.depth, |(_, view)| view)
    }
}
