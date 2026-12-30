//! Reusable spatial storage follows one world. A reader receives only
//! immutable handles to its snapshots and recorded paths.

use std::sync::Arc;

use thrum_core::Handle;

use super::{
    fixed,
    index::{self, Snapshot},
    rows::{Body, Input, Rows},
    standing::{Tracker, View},
};
use crate::{
    Entity, Layer, Result, Vec3,
    space::trajectory::{Paths, Tracked},
};

#[derive(Clone)]
pub(super) struct ReadRows {
    pub(super) current: Arc<Snapshot>,
    pub(super) motion: Arc<MotionRows>,
    pub(super) paths: Arc<Paths<Vec3>>,
}

/// The colliders of a scene in space, and how each has moved this tick.
#[derive(Default)]
pub(crate) struct SpaceRows {
    motion: Arc<MotionRows>,
    current: Arc<Snapshot>,
    paths: Arc<Paths<Vec3>>,
    tracker: Tracker,
}

#[derive(Clone, Default)]
pub(super) struct MotionRows {
    start: Rows,
    births: Rows,
    level: fixed::Collision,
}

impl MotionRows {
    pub(super) const fn level(&self) -> &fixed::Collision {
        &self.level
    }

    pub(super) const fn start(&self) -> &Rows {
        &self.start
    }

    pub(super) fn start_of(&self, entity: Entity) -> Option<&Body> {
        self.start.find(entity).or_else(|| self.births.find(entity))
    }
}

fn reuse<T: Default>(storage: &mut Arc<T>) -> &mut T {
    if Arc::get_mut(storage).is_none() {
        *storage = Arc::default();
    }
    Arc::get_mut(storage).expect("space owns its snapshot")
}

impl Tracked<Vec3> for SpaceRows {
    fn start_position(&self, entity: Entity) -> Option<Vec3> {
        self.motion.start_of(entity).map(|body| body.position)
    }

    fn paths(&mut self) -> &mut Arc<Paths<Vec3>> {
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
            .map_or(0, index::LayerRows::builds)
    }

    pub(crate) fn begin(&mut self, input: Input<'_>, level: fixed::Collision) {
        let motion = reuse(&mut self.motion);
        self.tracker.begin(input, &mut motion.start);
        motion.births.clear();
        motion.level = level;
    }

    pub(crate) fn newborn(&mut self, input: Input<'_>, spawned: &[Entity]) {
        Arc::make_mut(&mut self.motion)
            .births
            .newborn(input, spawned);
    }

    pub(super) fn read(
        &mut self,
        input: Input<'_>,
        subset: Option<&[(Entity, Handle)]>,
    ) -> Result<ReadRows> {
        let view = View::new(input, self.current.rows().seen());
        if subset.is_some() || !self.current.matches(&view) {
            reuse(&mut self.current).refresh(&mut self.tracker, &view, subset)?;
        }
        Ok(ReadRows {
            current: Arc::clone(&self.current),
            motion: Arc::clone(&self.motion),
            paths: Arc::clone(&self.paths),
        })
    }
}
