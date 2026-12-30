//! The grid and recorded motion belong to one world. Readers hold
//! immutable snapshots until their rule ends.

use std::sync::Arc;

use thrum_core::Handle;

use super::{
    collider::CellSize,
    fixed::Collision,
    layer::Layer,
    rows::{Body, Input, SpaceColumns},
    standing::{LayerRows, Standing},
    trajectory::{Paths, Tracked},
};
use crate::{Entity, Result, Vec2};

pub(super) struct ReadRows {
    pub(super) current: Arc<Standing>,
    pub(super) motion: Arc<MotionRows>,
    pub(super) paths: Arc<Paths>,
}

#[derive(Default)]
pub(crate) struct SpaceRows {
    motion: Arc<MotionRows>,
    current: Arc<Standing>,
    paths: Arc<Paths>,
    /// A tick began, and `current` has not been told.
    began: bool,
}

/// What stood where when the tick began, or when it was born in the tick.
#[derive(Clone, Default)]
pub(super) struct MotionRows {
    start: Arc<Standing>,
    births: Vec<Body>,
    level: Collision,
}

impl MotionRows {
    pub(super) const fn level(&self) -> &Collision {
        &self.level
    }

    pub(super) fn start(&self) -> &Standing {
        &self.start
    }

    fn born(&self, entity: Entity) -> Option<Body> {
        self.births
            .binary_search_by_key(&entity, |body| body.entity)
            .ok()
            .map(|index| self.births[index])
    }

    /// Where the entity in a slot began the tick.
    fn began(&self, slot: u32, entity: Entity) -> Option<Body> {
        self.start
            .at(slot)
            .filter(|body| body.entity == entity)
            .copied()
            .or_else(|| self.born(entity))
    }

    pub(super) fn start_of(&self, entity: Entity) -> Option<Body> {
        self.start.body(entity).or_else(|| self.born(entity))
    }
}

impl Tracked<Vec2> for SpaceRows {
    fn start_position(&self, entity: Entity) -> Option<Vec2> {
        self.motion.start_of(entity).map(|body| body.position)
    }

    fn paths(&mut self) -> &mut Arc<Paths> {
        &mut self.paths
    }
}

impl SpaceRows {
    pub(crate) fn cuts(&self, output: &mut Vec<Entity>) {
        output.extend(
            self.paths
                .iter()
                .filter_map(|(entity, trace)| trace.cut.then_some(*entity)),
        );
    }

    pub(crate) fn end_motion(&mut self) {
        if !self.paths.is_empty() {
            Arc::make_mut(&mut self.paths).clear();
        }
    }

    pub(crate) fn builds(&self) -> u64 {
        self.current.builds()
    }

    pub(crate) fn layer_builds(&self, layer: Layer) -> u64 {
        self.current
            .layers()
            .get(&layer)
            .map_or(0, LayerRows::builds)
    }

    pub(crate) fn begin(&mut self, input: Input<'_>, cell: CellSize, level: Collision) {
        if Arc::get_mut(&mut self.motion).is_none() {
            self.motion = Arc::default();
        }
        let motion = Arc::get_mut(&mut self.motion).expect("space owns the new tick");
        Standing::refresh(&mut motion.start, input, cell, false, |_, _| None);
        motion.births.clear();
        motion.level = level;
        self.began = true;
    }

    pub(crate) fn newborn(&mut self, input: Input<'_>, spawned: &[Entity]) {
        let columns = SpaceColumns::new(input);
        let births = &mut Arc::make_mut(&mut self.motion).births;
        for &entity in spawned {
            let handle = input
                .world
                .handle(entity.stable())
                .expect("new life in tentative world");
            if let Some(body) = columns.body(entity, handle)
                && let Err(index) = births.binary_search_by_key(&entity, |body| body.entity)
            {
                births.insert(index, body);
            }
        }
    }

    pub(super) fn read(
        &mut self,
        input: Input<'_>,
        cell: CellSize,
        subset: Option<&[(Entity, Handle)]>,
    ) -> Result<ReadRows> {
        let motion = &self.motion;
        let start = |slot, entity| motion.began(slot, entity);
        let current = if let Some(subset) = subset {
            Arc::new(Standing::in_scene(input, cell, subset, start))
        } else {
            Standing::refresh(
                &mut self.current,
                input,
                cell,
                std::mem::take(&mut self.began),
                start,
            );
            Arc::clone(&self.current)
        };
        current.check()?;
        Ok(ReadRows {
            current,
            motion: Arc::clone(motion),
            paths: Arc::clone(&self.paths),
        })
    }
}

#[cfg(test)]
mod inspection {
    impl super::SpaceRows {
        pub(crate) fn path_count(&self) -> usize {
            self.paths.len()
        }
    }
}
