//! Which thing drew a pixel, asked of a running host.

use super::{FrameTarget, FrameWorld, PreparedRenderer, RenderWorld, SceneSource};
use crate::{
    contribution::FeatureEntry,
    error::RenderError,
    extract::SourceTick,
    pick::{
        PickAsk, Picked, Thing, across,
        taken::{Taken, Window},
    },
};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Ask what draws a pixel of the next picture. A later question replaces one that no picture
    /// has answered yet.
    pub fn ask_pick(&mut self, ask: PickAsk) {
        self.pick.ask(ask);
    }

    /// The answer to the last question, once it is back from the GPU.
    pub fn take_pick(&mut self) -> Option<Result<Picked, RenderError>> {
        self.land_pick();
        self.pick.take()
    }

    /// The box in pixels that a thing fills on the last picture of its size, if it was drawn.
    #[must_use]
    pub fn thing_box(&self, thing: &Thing, extent: [u32; 2]) -> Option<[f32; 4]> {
        self.project_box(thing, extent, None)
    }

    fn project_box(
        &self,
        thing: &Thing,
        extent: [u32; 2],
        projection: Option<[[f32; 4]; 4]>,
    ) -> Option<[f32; 4]> {
        if let Thing::Interface(row) = thing {
            let interface = self.active.interface.as_ref()?;
            let [across, down] = interface.drawn_extent()?;
            let scale = [
                extent[0] as f32 / across.max(1) as f32,
                extent[1] as f32 / down.max(1) as f32,
            ];
            let found = interface.row_box(*row)?;
            return Some(std::array::from_fn(|side| found[side] * scale[side % 2]));
        }
        match (&self.prepared, &self.active.slots.first()?.target) {
            (PreparedRenderer::ThreeD(scene), _) => {
                scene.thing_box(self.contribution.as_deref(), thing, extent, projection)
            }
            (PreparedRenderer::TwoD(scene), FrameTarget::TwoD(target)) => {
                scene.thing_box(target, thing)
            }
            _ => None,
        }
    }

    /// Give a finished pick to whoever asked.
    pub(super) fn land_pick(&mut self) {
        let Some(landed) = self.pick.collect() else {
            return;
        };
        let answer = landed.result.map(|mut picked| {
            if let Some(view_proj) = landed.view_proj {
                self.box_solids(&mut picked, view_proj);
            }
            if let Some(window) = landed.window {
                window.place(&mut picked);
            }
            picked.hold_pixel();
            picked
        });
        if let Some(answer) = self.source.picked(landed.id, answer) {
            self.pick.deliver(answer);
        }
    }

    /// The solid thing of a 3D picture is only known now, so its box is found last.
    fn box_solids(&self, picked: &mut Picked, view_proj: [[f32; 4]; 4]) {
        for index in 0..picked.things.len() {
            if picked.things[index].bounds.is_none() {
                let found =
                    self.project_box(&picked.things[index].thing, picked.extent, Some(view_proj));
                picked.things[index].bounds = found;
            }
        }
    }

    /// Record a pick over the frame that was just submitted, when somebody asked for one.
    pub(super) fn record_pick(
        &mut self,
        slot: usize,
        source: SourceTick,
        submission: u64,
        first: bool,
    ) {
        if first {
            self.land_pick();
        }
        if !self.gate.permitted() {
            return;
        }
        if first {
            self.pick
                .begin(self.generation, || self.source.pick_asked());
        }
        let pane = self.active.pane;
        let extent = self.active.render_extent;
        let Some((ask, from_source)) = self.pick.for_view(|pixel| {
            pane.is_none_or(|pane| {
                pixel[0] >= extent[0]
                    || pixel[1] >= extent[1]
                    || (0..2).all(|axis| {
                        (pane.origin[axis]..pane.origin[axis] + pane.extent[axis])
                            .contains(&pixel[axis])
                    })
            })
        }) else {
            return;
        };
        match self.record_ask(slot, ask, source, submission, from_source) {
            Ok(taken) => self.pick.submitted(taken),
            Err(error) => {
                if let Some(answer) = self.source.picked(ask.id, Err(error)) {
                    self.pick.deliver(answer);
                }
            }
        }
    }

    fn record_ask(
        &mut self,
        slot: usize,
        mut ask: PickAsk,
        source: SourceTick,
        submission: u64,
        from_source: bool,
    ) -> Result<Taken, RenderError> {
        let target = &self.active.slots[slot].target;
        let extent = match target {
            FrameTarget::TwoD(target) => target.extent,
            FrameTarget::ThreeD(target) => {
                let texture = target.output_view().texture();
                [texture.width(), texture.height()]
            }
        };
        let window = self.active.pane.map(|pane| Window {
            origin: pane.origin,
            extent: self.active.render_extent,
        });
        let whole = window.map_or(extent, |window| window.extent);
        if ask.pixel[0] >= whole[0] || ask.pixel[1] >= whole[1] {
            return Err(RenderError::NoSuchPixel {
                pixel: ask.pixel,
                extent: whole,
            });
        }
        if let Some(window) = window {
            ask.pixel = std::array::from_fn(|axis| ask.pixel[axis] - window.origin[axis]);
        }
        if from_source {
            ask.interface = self.source.pick_view(ask, extent);
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("pick"),
            });
        let mut probes = self.pick.probes(&self.device, &mut encoder);
        let mut cut = false;
        if let Some(interface) = &self.active.interface
            && let Some(over) = interface.drawn_extent()
        {
            // The interface is painted at the size of the display, which may not be the scene's.
            probes.on(over, across(ask.pixel, extent, over));
            cut |= interface.pick(&mut probes, ask.interface);
        }
        let contribution: Option<&dyn FeatureEntry> = self.contribution.as_deref();
        let (solids, view_proj, shaken) = match (&self.prepared, target) {
            (PreparedRenderer::ThreeD(scene), FrameTarget::ThreeD(target)) => {
                let (pick, shaken) = scene.pick(
                    &self.queue,
                    target,
                    contribution,
                    (ask.pixel, extent),
                    &mut probes,
                )?;
                cut |= pick.cut;
                (Some(pick.solids), Some(pick.view_proj), Some(shaken))
            }
            (PreparedRenderer::TwoD(scene), FrameTarget::TwoD(target)) => {
                probes.on(extent, ask.pixel);
                cut |= scene.pick(target, &mut probes);
                (None, None, None)
            }
            _ => return Err(RenderError::StaleTarget),
        };
        let (landing, layers) = probes.finish();
        let sent = self.gate.send(&self.queue, [encoder.finish()]);
        if let Some(shaken) = shaken {
            shaken.restore(&self.queue);
        }
        sent.ok_or(RenderError::StaleTarget)?;
        Ok(Taken {
            ask,
            source,
            submission,
            extent,
            window,
            layers,
            solids,
            cut,
            view_proj,
            landing,
        })
    }

    /// Tell the source where the things it marks are on the picture that was just submitted.
    pub(super) fn follow_marks(&mut self, slot: usize) {
        let marked = self.source.marked();
        if marked.is_empty() {
            return;
        }
        let extent = match &self.active.slots[slot].target {
            FrameTarget::TwoD(target) => target.extent,
            FrameTarget::ThreeD(target) => {
                let texture = target.output_view().texture();
                [texture.width(), texture.height()]
            }
        };
        let boxes = marked
            .iter()
            .map(
                |thing| match (&self.prepared, &self.active.slots[slot].target) {
                    (PreparedRenderer::TwoD(scene), FrameTarget::TwoD(target))
                        if !matches!(thing, Thing::Interface(_)) =>
                    {
                        scene.thing_box(target, thing)
                    }
                    _ => self.thing_box(thing, extent),
                },
            )
            .collect();
        self.source.mark_boxes(extent, boxes);
    }
}
