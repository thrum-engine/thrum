//! Record declared effects against one prepared target and frame.

use super::{RenderError, SceneContext};
use crate::{
    features::effect::{access::EffectCadence, after_opaque::AfterOpaqueKind},
    graph::{CompiledPass, GraphColorAttachment, GraphDepthAttachment, ResourceScope},
    pass_key::PassKey,
};
use std::sync::Arc;

impl super::OffscreenTarget {
    pub(crate) fn first_late_pass(&self) -> Option<&Arc<str>> {
        if !self.effects.has_late_pass() {
            return None;
        }
        self.graph(false)
            .plan()
            .pass_bindings()
            .find(|(_, pass)| {
                pass.key
                    == Some(PassKey::AfterOpaque(
                        crate::pass_key::ContributionIndex::FIRST,
                    ))
            })
            .map(|(_, pass)| &pass.name)
    }
}

impl SceneContext<'_> {
    pub(super) fn effect(
        &mut self,
        index: usize,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let Some(contribution) = self.contribution.as_deref_mut() else {
            return Ok(());
        };
        let graph = self.prepared.effect_graph();
        let declaration = &graph.passes[index];
        if compiled.kind == Some(crate::graph::PassKind::Render) {
            let attachment = declaration
                .attachments()
                .next()
                .ok_or(RenderError::GraphPassMismatch)?;
            if (self.contribution_frame.time.capture
                && matches!(
                    graph.resources[attachment.resource].1,
                    ResourceScope::Persistent { .. }
                ))
                || (declaration.cadence == EffectCadence::Skippable
                    && !contribution.effect_runs(index, &self.contribution_frame))
            {
                return Ok(());
            }
            let target = contribution
                .effect_draw_target(index)
                .ok_or(RenderError::GraphPassMismatch)?;
            let color = compiled
                .single_color_attachment(&target.view, target.clear)
                .ok_or(RenderError::GraphPassMismatch)?;
            let mut pass = compiled
                .begin_render(
                    self.encoder,
                    [Some(color)],
                    None,
                    self.generation,
                    self.timings.as_deref_mut(),
                )?
                .ok_or(RenderError::GraphPassMismatch)?;
            contribution.draw_effect(index, &mut pass, &self.contribution_frame);
        } else {
            // The first of a chain that runs opens the encoder and takes the rest along.
            let mut steps = graph.chain(index);
            if steps.find(|&step| contribution.effect_runs(step, &self.contribution_frame))
                != Some(index)
            {
                return Ok(());
            }
            let mut pass = compiled
                .begin_compute(self.encoder, self.generation, self.timings.as_deref_mut())?
                .ok_or(RenderError::GraphPassMismatch)?;
            let mut encoded = vec![index];
            encoded.extend(
                steps.filter(|&step| contribution.effect_runs(step, &self.contribution_frame)),
            );
            for &step in &encoded {
                contribution.encode_effect(step, &mut pass, &self.contribution_frame);
            }
            drop(pass);
            for step in encoded {
                contribution.encode_effect_readback(step, self.encoder);
                self.overlay_written |= graph.writes_overlay(step);
            }
            return Ok(());
        }
        self.overlay_written |= graph.writes_overlay(index);
        Ok(())
    }
}

impl SceneContext<'_> {
    pub(super) fn refraction_copy(&mut self) -> Result<(), RenderError> {
        let source = self
            .target
            .textures
            .texture(&self.target.plan.ids.scene)
            .ok_or(RenderError::GraphPassMismatch)?;
        let dest = self
            .target
            .plan
            .ids
            .refraction
            .as_ref()
            .and_then(|id| self.target.textures.texture(id))
            .ok_or(RenderError::GraphPassMismatch)?;
        self.encoder.copy_texture_to_texture(
            source.as_image_copy(),
            dest.as_image_copy(),
            source.size(),
        );
        Ok(())
    }
    pub(super) fn after_opaque(
        &mut self,
        index: usize,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let declaration = &self.prepared.effect_graph.after_opaque[index];
        let pre_tone = match declaration.kind {
            AfterOpaqueKind::Compute => return self.after_opaque_compute(index, compiled),
            AfterOpaqueKind::Render | AfterOpaqueKind::LitRender => false,
            AfterOpaqueKind::PreTone => true,
        };
        if (pre_tone || declaration.cadence == EffectCadence::Skippable)
            && !self
                .contribution
                .as_deref()
                .is_some_and(|effect| effect.after_opaque_runs(index, &self.contribution_frame))
        {
            return Ok(());
        }
        let (colour, colour_view) = if pre_tone {
            (&self.graph_ids.pre_tone.colour, &self.target.display.colour)
        } else {
            (&self.graph_ids.scene, &self.target.scene_view)
        };
        let attachment = |resource, view| {
            Some(GraphColorAttachment {
                resource,
                view,
                range: 0..1,
                clear: wgpu::Color::BLACK,
            })
        };
        let mut pass = if pre_tone {
            compiled.begin_render(
                self.encoder,
                [attachment(colour, colour_view)],
                None,
                self.generation,
                self.timings.as_deref_mut(),
            )?
        } else {
            compiled.begin_render(
                self.encoder,
                [
                    attachment(colour, colour_view),
                    attachment(&self.graph_ids.motion, &self.target.motion_view),
                    attachment(&self.graph_ids.reactive, &self.target.reactive_view),
                ],
                declaration.write_depth.then_some(GraphDepthAttachment {
                    resource: &self.graph_ids.depth,
                    view: &self.target.depth,
                    range: 0..1,
                    clear: 0.0,
                    renewed: false,
                }),
                self.generation,
                self.timings.as_deref_mut(),
            )?
        }
        .ok_or(RenderError::GraphPassMismatch)?;
        if colour == &self.graph_ids.scene {
            self.target.set_drawn_viewport(&mut pass);
        }
        self.prepared
            .bind_view(&mut pass, self.target, &self.target.view_bind_group);
        if declaration.kind == AfterOpaqueKind::LitRender {
            self.prepared
                .bind_forward_lighting(&mut pass, self.target, self.exposure_side)?;
            if declaration.depth {
                pass.set_bind_group(2, self.target.effects.inputs(index)?, &[]);
            }
        } else {
            pass.set_bind_group(1, self.target.effects.inputs(index)?, &[]);
        }
        if let Some(contribution) = self.contribution.as_deref() {
            contribution.draw_after_opaque(index, &mut pass, &self.contribution_frame);
        }
        Ok(())
    }
    fn after_opaque_compute(
        &mut self,
        index: usize,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        if let Some(contribution) = self.contribution.as_deref_mut()
            && contribution.after_opaque_runs(index, &self.contribution_frame)
        {
            let mut pass = compiled
                .begin_compute(self.encoder, self.generation, self.timings.as_deref_mut())?
                .ok_or(RenderError::GraphPassMismatch)?;
            self.prepared
                .view_binding(self.target, &self.target.view_bind_group)
                .compute(&mut pass, 0);
            pass.set_bind_group(1, self.target.effects.inputs(index)?, &[]);
            contribution.encode_after_opaque(index, &mut pass, &self.contribution_frame);
            drop(pass);
            contribution.encode_after_opaque_readback(index, self.encoder);
        }
        Ok(())
    }
}
