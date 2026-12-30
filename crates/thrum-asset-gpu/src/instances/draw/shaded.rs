//! Copies that wear a game's surface shader.

use std::sync::{MutexGuard, PoisonError};

use thrum_render::contribution::SecondaryShadowCascade;
use thrum_render::runtime::RenderPipeline;

use super::{Bound, Geometry, List, Opened, Shape, Wear};
use crate::draw::model::Finish;
use crate::shaded::programs::{Form, Programs};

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
            draws += shaded.draw(
                pass,
                view,
                (shape.form(), &wear.parts),
                &(0..copies),
                |form, finish| with(&programs, (shader, form, finish)),
            );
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
