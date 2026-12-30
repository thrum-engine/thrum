//! Keep tick-start and rule-entry colliders independently current. Each view holds
//! its own place in both write trails. Neither can advance the other's place.

use std::sync::Arc;

use thrum_core::{
    Handle,
    sim::{ChangePoint, WorldRead},
};

use super::{
    Bindings, Collider3d, Layer, ReadContext, Rows, Snapshot, SpaceColumns, Tree, collider_error,
    reuse,
};
use crate::{Entity, Result, Transform3d};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Seen {
    colliders: ChangePoint,
    transforms: ChangePoint,
    members: u64,
    tree: u64,
}

struct View<'a> {
    columns: SpaceColumns<'a>,
    now: Seen,
    colliders: Option<&'a [u32]>,
    transforms: Option<&'a [u32]>,
}

impl<'a> View<'a> {
    fn new(
        world: &'a WorldRead<'_>,
        bindings: &Bindings,
        tree: &'a Tree,
        after: Option<Seen>,
    ) -> Self {
        let columns = SpaceColumns::new(world, bindings, tree);
        let colliders = world
            .changed_since(
                bindings.read::<Collider3d>(),
                after.map(|seen| seen.colliders),
            )
            .expect("declared collider read");
        let transforms = world
            .changed_since(
                bindings.read::<Transform3d>(),
                after.map(|seen| seen.transforms),
            )
            .expect("declared transform read");
        Self {
            now: Seen {
                colliders: colliders.now,
                transforms: transforms.now,
                members: columns.colliders.members(),
                tree: tree.stamp(),
            },
            columns,
            colliders: colliders.slots,
            transforms: transforms.slots,
        }
    }

    /// The order of bodies and of each layer's slots must still hold. The
    /// write trail also checks world identity and refuses a missed interval.
    fn edits(&self, after: Option<Seen>) -> Option<(&[u32], &[u32])> {
        let seen = after?;
        if seen.members != self.now.members || seen.tree != self.now.tree {
            return None;
        }
        Some((self.colliders?, self.transforms?))
    }
}

#[derive(Default)]
pub(super) struct Tracker {
    ordered: Vec<(Entity, Handle)>,
    dirty: Vec<u32>,
    one: Rows,
    changed: Vec<usize>,
    layers: Vec<Layer>,
}

impl Tracker {
    pub(super) fn begin(
        &mut self,
        world: &WorldRead<'_>,
        bindings: &Bindings,
        tree: &Tree,
        rows: &mut Rows,
    ) {
        let view = View::new(world, bindings, tree, rows.seen);
        if rows.seen != Some(view.now) {
            self.refresh(rows, &view, None);
        }
    }

    pub(super) fn current(
        &mut self,
        context: &ReadContext<'_>,
        current: &mut Arc<Snapshot>,
    ) -> Result {
        let world = context.world.expect("space snapshot before rule loans");
        let candidate = context.candidate;
        // A scene can be starting while the previous scene's entities
        // still occupy the world. The scene's explicit list wins then.
        let subset = (candidate.entities_valid && !candidate.lists_world(world))
            .then_some(context.entities.as_slice());
        let view = View::new(
            world,
            context.bindings,
            &candidate.state.hierarchy.tree,
            current.rows.seen,
        );
        if subset.is_none() && !current.needs_sync && current.rows.seen == Some(view.now) {
            return Ok(());
        }
        let snapshot = reuse(current);
        let rebuilt = self.refresh(&mut snapshot.rows, &view, subset);
        if let Some((entity, reason)) = snapshot.rows.fault.take() {
            return Err(collider_error(entity, reason));
        }
        if rebuilt || snapshot.needs_sync {
            snapshot.rebuild()
        } else {
            snapshot.adjust(&self.changed, &mut self.layers)
        }
    }

    /// Returns whether rows were rebuilt, so that a layer's slots must
    /// be assigned again. A fault always comes from a spawn-ordered walk.
    fn refresh(
        &mut self,
        rows: &mut Rows,
        view: &View<'_>,
        subset: Option<&[(Entity, Handle)]>,
    ) -> bool {
        self.changed.clear();
        let columns = &view.columns;
        if let Some(entities) = subset {
            rows.rebuild(columns, entities);
            return true;
        }
        let rebuilt = !self.patch(rows, view);
        if rebuilt {
            self.ordered.clear();
            self.ordered
                .extend(columns.colliders.slots().filter_map(|slot| {
                    let live = columns.world.live_at_slot(slot)?;
                    Some((Entity(live.stable_id().0), live.handle()))
                }));
            self.ordered.sort_unstable_by_key(|&(entity, _)| entity);
            rows.rebuild(columns, &self.ordered);
        }
        rows.seen = rows.fault.is_none().then_some(view.now);
        rebuilt
    }

    fn patch(&mut self, rows: &mut Rows, view: &View<'_>) -> bool {
        let Some((colliders, transforms)) = view.edits(rows.seen) else {
            return false;
        };
        let columns = &view.columns;
        if !self.list(columns, colliders, transforms) {
            return false;
        }
        columns.world.look_at(self.dirty.len());
        rows.visits = rows.visits.saturating_add(self.dirty.len());
        for &slot in &self.dirty {
            let Some(live) = columns.world.live_at_slot(slot) else {
                continue;
            };
            let entity = Entity(live.stable_id().0);
            self.one.clear();
            let Some(mut body) = columns.body(entity, live.handle(), &mut self.one) else {
                // Membership and the family tree still match. This slot
                // also had no active collider at the last read.
                continue;
            };
            let Ok(index) = rows
                .bodies
                .binary_search_by_key(&entity, |body| body.entity)
            else {
                return false;
            };
            let before = &rows.bodies[index];
            if self.one.fault.is_some()
                || before.layer != body.layer
                || before.sensor != body.sensor
                || before.parts.len() != body.parts.len()
            {
                return false;
            }
            body.parts = before.parts.clone();
            if before == &body && rows.parts(before) == self.one.parts {
                continue;
            }
            rows.parts[body.parts.start as usize..body.parts.end as usize]
                .copy_from_slice(&self.one.parts);
            rows.bodies[index] = body;
            self.changed.push(index);
        }
        true
    }

    /// A parent carries its descendants even when it has no collider. Stop
    /// expansion once it costs more than walking the collider column.
    fn list(&mut self, columns: &SpaceColumns<'_>, colliders: &[u32], transforms: &[u32]) -> bool {
        let limit = columns.colliders.held().saturating_mul(2);
        if colliders.len() + transforms.len() > limit {
            return false;
        }
        self.dirty.clear();
        self.dirty.extend_from_slice(transforms);
        if columns.tree.attached() {
            let mut cursor = 0;
            while cursor < self.dirty.len() {
                let slot = self.dirty[cursor];
                cursor += 1;
                let Some(live) = columns.world.live_at_slot(slot) else {
                    continue;
                };
                for &child in columns.tree.children(Entity(live.stable_id().0)) {
                    if self.dirty.len() + colliders.len() >= limit {
                        return false;
                    }
                    if let Some(handle) = columns.world.handle(child.stable()) {
                        self.dirty.push(handle.slot);
                    }
                }
            }
        }
        self.dirty.extend_from_slice(colliders);
        self.dirty.sort_unstable();
        self.dirty.dedup();
        true
    }
}

impl Rows {
    fn rebuild(&mut self, columns: &SpaceColumns<'_>, entities: &[(Entity, Handle)]) {
        self.clear();
        columns.world.look_at(entities.len());
        self.rebuilds = self.rebuilds.saturating_add(1);
        self.visits = self.visits.saturating_add(entities.len());
        for &(entity, handle) in entities {
            if let Some(body) = columns.body(entity, handle, self) {
                self.bodies.push(body);
            }
        }
    }
}

#[cfg(test)]
mod tests;
