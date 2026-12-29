//! Replay the scene and contribution picks for each visible group of marked things.

use super::{
    PreparedSynthetic, SceneContext,
    forward::CameraDraw,
    marks::{self, Target},
};
use crate::{
    error::RenderError,
    features::entry::FeatureEntry,
    graph::CompiledPass,
    pick::{PickPass, PickView, Thing},
};
use wgpu::util::DeviceExt;

impl PreparedSynthetic {
    /// Whether the next picture has a mark, and whether it has an outline.
    pub(super) fn marked(&self) -> [bool; 2] {
        self.marks
            .as_ref()
            .map_or([false; 2], marks::Prepared::marked)
    }

    /// The frame's view with its shaking taken out, in each of the places that a frame reads its own from.
    fn steady_view(&self, device: &wgpu::Device) -> wgpu::Buffer {
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        let mut record = view.view_record(&self.view_sample, f32::from_bits(self.exposure_bits));
        record.audience = u32::from(self.view_id.audience());
        record.view_proj = view.view_proj_columns();
        let mut bytes = vec![0_u8; self.view_stride as usize + size_of_val(&record)];
        for at in [0, self.view_stride as usize] {
            bytes[at..at + size_of_val(&record)].copy_from_slice(bytemuck::bytes_of(&record));
        }
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("steady view"),
            contents: &bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        })
    }
}

impl SceneContext<'_> {
    pub(super) fn marks(&mut self, compiled: &CompiledPass) -> Result<(), RenderError> {
        let missing = || RenderError::GraphPassMismatch;
        let prepared = self.prepared.marks.as_ref().ok_or_else(missing)?;
        let target = self.target.marks.as_ref().ok_or_else(missing)?;
        let ids = self.graph_ids.marks.as_ref().ok_or_else(missing)?;
        let kinds = prepared.kinds();
        if kinds.is_empty() {
            return Ok(());
        }
        target.clear(ids, self.recording(compiled))?;
        let device = self.prepared.capabilities.site();
        let steady = self.prepared.steady_view(device);
        let group = self
            .prepared
            .whole_view_group(device, self.target, Some(&steady));
        let drawn = self.target.drawn;
        let overlay = prepared.overlay(device, target, &self.target.depth, self.prepared.shaken());
        for (mark, things) in &kinds {
            let contribution = self.contribution.as_deref();
            let boxes = things
                .iter()
                .filter_map(|thing| self.prepared.marked_box(contribution, thing, drawn));
            let region = marks::region(boxes, drawn);
            if region[2] == 0 || region[3] == 0 {
                continue;
            }
            self.draw_marked(target, &group, things)?;
            overlay.apply(self.encoder, *mark, region);
        }
        Ok(())
    }

    /// Draw these things alone, for how far off each pixel of them is.
    fn draw_marked(
        &mut self,
        target: &Target,
        group: &wgpu::BindGroup,
        things: &[Thing],
    ) -> Result<(), RenderError> {
        let view = self.prepared.pending_view.as_ref();
        let view = view.unwrap_or(&self.prepared.view_sample);
        let whole = view.view_proj_columns();
        let mut pass = target.draw(self.encoder);
        self.target.set_drawn_viewport(&mut pass);
        let mut picked = PickPass {
            pass: &mut pass,
            view: PickView {
                pixel: whole,
                view_proj: whole,
            },
            things: Vec::new(),
            seen: 0,
            from: 0,
            only: Some(things),
        };
        let side = self.exposure_side;
        let rows: Vec<u32> = things.iter().filter_map(Thing::row).collect();
        if !rows.is_empty() {
            self.prepared.bind_forward(
                picked.pass,
                self.target,
                group,
                side,
                CameraDraw::Forward,
            )?;
            let offset = self.prepared.view_stride * (self.target.frame_revision & 1) as u32;
            self.prepared
                .draw_rows(&mut picked, (group, offset), &|slot| rows.contains(&slot))?;
        }
        if let Some(contribution) = self.contribution.as_deref() {
            self.prepared.bind_forward(
                picked.pass,
                self.target,
                group,
                side,
                CameraDraw::Forward,
            )?;
            contribution.draw_picked(&mut picked);
        }
        Ok(())
    }
}

impl PreparedSynthetic {
    fn shaken(&self) -> [f32; 2] {
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        if view.raster_jitter_enabled() {
            view.raster_jitter_pixels()
        } else {
            [0.0; 2]
        }
    }

    /// The box that a marked thing fills on the scene as it is drawn, in its pixels, or none for one that
    /// shows nothing now.
    fn marked_box(
        &self,
        contribution: Option<&dyn FeatureEntry>,
        thing: &Thing,
        drawn: [u32; 2],
    ) -> Option<[f32; 4]> {
        let filled = match thing {
            Thing::Instance(slot) => self.row_box(*slot),
            _ => contribution?.thing_bounds(thing),
        }?;
        let view = self.pending_view.as_ref().unwrap_or(&self.view_sample);
        let corners = crate::pick::box_corners(filled);
        crate::pick::screen_box(view.view_proj_columns(), corners, drawn)
    }
}
