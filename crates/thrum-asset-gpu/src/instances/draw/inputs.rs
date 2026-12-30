//! Shader inputs for the submitted and current pictures of one instance list.

use crate::draw::model::{Finish, ModelPart};
use crate::shaded::programs::{Form, Programs, Values};
use std::ops::Range;
use thrum_render::contribution::SecondaryViewFrame;
use thrum_render::hook::Worn;
use thrum_render::runtime::{PipelineDevice, RenderPipeline};

/// How far a hole that grows moves a shadow's edge in a picture, at most, in metres.
const FRAYS: f32 = 0.05;

/// What the shaders of one list read.
pub(super) struct Shaded {
    values: Values,
    /// The rows of the copies beside those values, once anything was drawn.
    group: Option<crate::shaded::programs::ShadedBindings>,
}

impl Shaded {
    pub(super) fn new(device: &PipelineDevice, queue: &wgpu::Queue) -> Self {
        Self {
            values: Values::new(device, queue),
            group: None,
        }
    }

    pub(super) fn begin(&mut self, programs: &Programs) {
        self.values.begin(&programs.stage.shaders);
    }

    pub(super) fn submitted(&mut self) {
        self.values.submitted();
    }

    /// Keep a copy's shader input row and the extent of its change together.
    pub(super) fn sample(
        &mut self,
        programs: &Programs,
        worn: &Worn,
        before: Option<&Worn>,
    ) -> (f32, u32) {
        let sways = self.sways(programs, worn, before);
        let row = self.values.row(&programs.stage.shaders, worn, before);
        (sways, row)
    }

    /// How far a shader moved a copy's shadow since the last picture, where it wore `before`.
    fn sways(&self, programs: &Programs, worn: &Worn, before: Option<&Worn>) -> f32 {
        let own = programs.casts_its_own(worn.shader);
        if own && before.is_none_or(|before| self.values.changes(programs, worn, before)) {
            programs.reach(worn.shader).max(FRAYS)
        } else {
            0.0
        }
    }

    /// Write what the shaders read in this picture, and bind it beside the copies' `rows`.
    pub(super) fn write(
        &mut self,
        programs: &Programs,
        rows: &wgpu::Buffer,
        camera: [f32; 3],
        views: &[SecondaryViewFrame],
    ) {
        let glow = programs.stage.shaders.picture().glow[1];
        self.values.write_views(views, glow);
        let other = self.values.write(camera, glow);
        if other
            || self
                .group
                .as_ref()
                .is_none_or(|held| !held.matches(programs, rows))
        {
            self.group = Some(programs.bind(rows, &self.values));
        }
    }

    pub(super) fn bind(&self, pass: &mut wgpu::RenderPass<'_>, view: Option<usize>) {
        self.group
            .as_ref()
            .expect("written with the rows it draws")
            .bind(pass, view);
    }

    /// Draw some of the copies of a wear, whose geometry is bound, and count the draws.
    pub(super) fn draw<'a>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: Option<usize>,
        (form, parts): (Form, &[ModelPart]),
        copies: &Range<u32>,
        with: impl Fn(Form, Finish) -> Option<&'a RenderPipeline>,
    ) -> usize {
        self.bind(pass, view);
        let mut draws = 0;
        for part in parts {
            if let Some(pipeline) = with(form, part.finish) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(2, &part.material, &[]);
                pass.draw_indexed(part.indices.clone(), 0, copies.clone());
                draws += 1;
            }
        }
        draws
    }
}
