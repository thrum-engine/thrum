//! Project the scene's shader selection and mesh rows into a contribution's surface pass.

use super::{
    OffscreenTarget, PreparedSynthetic, SceneContext, buckets::PipelineClass,
    recording::PassRecording, surfaces::ShadedRow,
};
use crate::{error::RenderError, graph::CompiledPass, hook::Part};

impl PreparedSynthetic {
    /// Take in what the things of this picture wear, before its rows are laid out.
    pub(super) fn follow_surfaces(&mut self, queue: &wgpu::Queue) {
        if let Some(surfaces) = &self.surfaces {
            surfaces.show(queue);
            if let Some(route) = &mut self.bucket_route {
                route.follow_parts(&surfaces.stage().shaders);
            }
        }
    }

    /// The scene's rows that a contribution draws in the scene's place, as they stand in this picture.
    pub(super) fn shaded_rows(&self) -> Vec<ShadedRow> {
        let (Some(surfaces), Some(route)) = (&self.surfaces, &self.bucket_route) else {
            return Vec::new();
        };
        if !route.has_shaded() {
            return Vec::new();
        }
        let alpha = self.mounted.history.presentation_alpha();
        let rows = self.instance_upload.drawn_rows();
        rows.filter(|(_, row)| route.part_of(row) != Part::Plain)
            .filter_map(|(slot, row)| {
                let mesh = self.mesh_arena.row(route.mesh_for_slot(slot))?;
                let (indices, base_vertex) = route.range_for_slot(slot);
                Some(ShadedRow {
                    slot,
                    life: row.generation(),
                    material: row.material(),
                    audience: row.audience(),
                    worn: surfaces.stage().shaders.worn(row.material() as usize)?,
                    transform: row.presented(alpha),
                    // A dressed eye gets its own surface. The shared body
                    // remains the only caster for both Sun and lamps.
                    casts_shadow: row.canonical() && row.casts_shadow(),
                    two_sided: PipelineClass::of(row) != PipelineClass::Ordinary,
                    mesh_box: mesh.bounds,
                    indices,
                    base_vertex,
                })
            })
            .collect()
    }
}

impl SceneContext<'_> {
    pub(super) fn shaded_surfaces(&mut self, compiled: &CompiledPass) -> Result<(), RenderError> {
        let Some(contribution) = self.contribution.as_deref() else {
            return Ok(());
        };
        if !contribution.shades() {
            return Ok(());
        }
        let (ids, target) = self
            .graph_ids
            .surfaces
            .as_ref()
            .zip(self.target.surfaces.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        let recording = PassRecording::new(
            compiled,
            self.encoder,
            self.generation,
            self.timings.as_deref_mut(),
        );
        let mut pass = target.begin(ids, recording)?;
        self.target.set_drawn_viewport(&mut pass);
        self.prepared
            .bind_view(&mut pass, self.target, &self.target.view_bind_group);
        contribution.draw_shaded(&mut pass);
        Ok(())
    }
}

impl PreparedSynthetic {
    /// Light what the pass before kept, in the forward pass or, `picked`, in a pick of its picture.
    pub(super) fn light_shaded(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &OffscreenTarget,
        view_group: &wgpu::BindGroup,
        exposure_side: usize,
        picked: bool,
    ) -> Result<(), RenderError> {
        let (Some(surfaces), Some(kept)) = (&self.surfaces, &target.surfaces) else {
            return Ok(());
        };
        surfaces.bind_pipeline(pass, self.draws_dry_material())?;
        self.bind_view(pass, target, view_group);
        self.bind_forward_lighting(pass, target, exposure_side)?;
        kept.light(pass, picked);
        Ok(())
    }
}
