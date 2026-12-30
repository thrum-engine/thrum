//! Copies that wear a game's surface shader.

use std::ops::Range;
use std::sync::{MutexGuard, PoisonError};

use thrum_render::contribution::{SecondaryShadowCascade, SecondaryViewFrame};
use thrum_render::hook::Worn;
use thrum_render::runtime::{PipelineDevice, RenderPipeline};

use super::{Bound, Geometry, List, Opened, Shape, Wear};
use crate::draw::model::Finish;
use crate::shaded::{Form, Programs, Values};

/// How far a hole that grows moves a shadow's edge in a picture, at most, in metres.
const FRAYS: f32 = 0.05;

/// What the shaders of one list read.
pub(super) struct Shaded {
    pub(super) values: Values,
    /// The rows of the copies beside those values, once anything was drawn.
    group: Option<crate::shaded::ShadedBindings>,
}

impl Shape {
    pub(super) fn form(&self) -> Form {
        match self.geometry {
            Geometry::Still(_) => Form::Mesh,
            Geometry::Moving(_) | Geometry::Worn(_) => Form::Skin,
        }
    }
}

impl Wear {
    /// What draws its shadow, if that is the shader's own.
    pub(super) fn casts_its_own<'a>(
        &self,
        programs: Option<&'a Programs>,
    ) -> Option<(&'a Programs, usize)> {
        let (shader, programs) = self.shader.zip(programs)?;
        programs.casts_its_own(shader).then_some((programs, shader))
    }
}

impl Opened {
    pub(super) fn programs(&self) -> Option<MutexGuard<'_, Programs>> {
        let programs = self.shaded.as_ref()?;
        Some(programs.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Have the shaders ready for every part of these models.
    pub(super) fn dress<'a>(&self, shapes: impl Iterator<Item = &'a Shape>) {
        if let Some(mut programs) = self.programs() {
            programs.dress(shapes.flat_map(|shape| {
                let form = shape.form();
                let parts = shape.wears[0].parts.iter();
                parts.map(move |part| (form, part.finish))
            }));
        }
    }
}

impl Shaded {
    pub(super) fn new(device: &PipelineDevice, queue: &wgpu::Queue) -> Self {
        Self {
            values: Values::new(device, queue),
            group: None,
        }
    }

    /// How far a shader moved a copy's shadow since the last picture, where it wore `before`.
    pub(super) fn sways(&self, programs: &Programs, worn: &Worn, before: Option<&Worn>) -> f32 {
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
        (shape, wear): (&Shape, &Wear),
        copies: &Range<u32>,
        with: impl Fn(Form, Finish) -> Option<&'a RenderPipeline>,
    ) -> usize {
        self.bind(pass, view);
        let mut draws = 0;
        for part in &wear.parts {
            if let Some(pipeline) = with(shape.form(), part.finish) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(2, &part.material, &[]);
                pass.draw_indexed(part.indices.clone(), 0, copies.clone());
                draws += 1;
            }
        }
        draws
    }
}

impl Bound {
    /// Draw the copies of one list whose wear `admits`, each as `with` says.
    fn draw_worn(
        &self,
        view: Option<usize>,
        list: List,
        pass: &mut wgpu::RenderPass<'_>,
        admits: impl Fn(&Programs, usize) -> bool,
        with: impl for<'a> Fn(&'a Programs, (usize, Form, Finish)) -> Option<&'a RenderPipeline>,
    ) -> usize {
        let Some(programs) = self.opened.programs() else {
            return 0;
        };
        let state = self.state.borrow();
        let named = |of: List| state.ranges.iter().find(move |(name, _)| *name == of);
        let ranges = named(list).or_else(|| {
            let everything = matches!(list, List::Sun(_));
            everything.then(|| named(List::Casters)).flatten()
        });
        let (Some((_, ranges)), Some(shaded)) = (ranges, &state.shaded) else {
            return 0;
        };
        let mut draws = 0;
        for ((shape, wear), range) in state.wears().zip(ranges) {
            let Some(shader) = wear.shader.filter(|shader| admits(&programs, *shader)) else {
                continue;
            };
            if range.is_empty() {
                continue;
            }
            let rows = state.lists.slice(range.clone());
            shape.geometry.bind(pass, false, !wear.painted, rows);
            let copies = u32::try_from((range.end - range.start) / 4).unwrap_or(0);
            draws += shaded.draw(pass, view, (shape, wear), &(0..copies), |form, finish| {
                with(&programs, (shader, form, finish))
            });
        }
        draws
    }

    pub(super) fn keep_shaded(&self, view: Option<usize>, pass: &mut wgpu::RenderPass<'_>) {
        let draws = self.draw_worn(
            view,
            view.map_or(List::Main, List::View),
            pass,
            |_, _| true,
            |programs, (shader, form, finish)| Some(programs.kept(shader, form, finish)),
        );
        let stats = &mut self.state.borrow_mut().stats;
        stats.draws += draws;
        if view.is_none() {
            stats.main_draws += draws;
        }
    }

    pub(super) fn cast_shaded(
        &self,
        view: Option<usize>,
        list: List,
        map: Option<&SecondaryShadowCascade>,
        pass: &mut wgpu::RenderPass<'_>,
    ) -> usize {
        self.draw_worn(
            view,
            list,
            pass,
            Programs::casts_its_own,
            |programs, kind| programs.cast(map, kind),
        )
    }
}
