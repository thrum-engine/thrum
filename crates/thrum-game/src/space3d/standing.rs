//! Keep tick-start and rule-entry colliders independently current. Each view holds
//! its own place in both write trails. Neither can advance the other's place.

use super::rows::{Input, Rows, Seen, SpaceColumns};
use crate::Entity;
use thrum_core::Handle;

pub(super) struct View<'a> {
    columns: SpaceColumns<'a>,
    pub(super) now: Seen,
    colliders: Option<&'a [u32]>,
    transforms: Option<&'a [u32]>,
}

impl<'a> View<'a> {
    pub(super) fn new(input: Input<'a>, after: Option<Seen>) -> Self {
        let columns = SpaceColumns::new(input);
        let world = input.world;
        let colliders = world
            .changed_since(input.colliders, after.map(|seen| seen.colliders))
            .expect("declared collider read");
        let transforms = world
            .changed_since(input.transforms, after.map(|seen| seen.transforms))
            .expect("declared transform read");
        Self {
            now: Seen {
                colliders: colliders.now,
                transforms: transforms.now,
                members: columns.colliders.members(),
                tree: input.tree.stamp(),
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
}

impl Tracker {
    pub(super) fn begin(&mut self, input: Input<'_>, rows: &mut Rows) {
        let view = View::new(input, rows.seen());
        if rows.seen() != Some(view.now) {
            let _ = self.refresh(rows, &view, None);
        }
    }

    /// The changed positions when every layer can keep its slots. No
    /// list means a full rebuild in spawn order, also on any bad row.
    pub(super) fn refresh<'a>(
        &'a mut self,
        rows: &mut Rows,
        view: &View<'_>,
        subset: Option<&[(Entity, Handle)]>,
    ) -> Option<&'a [usize]> {
        self.changed.clear();
        let columns = &view.columns;
        if let Some(entities) = subset {
            rows.rebuild(columns, entities, None);
            return None;
        }
        if self.patch(rows, view) {
            return Some(&self.changed);
        }
        self.ordered.clear();
        self.ordered
            .extend(columns.colliders.slots().filter_map(|slot| {
                let live = columns.world.live_at_slot(slot)?;
                Some((Entity(live.stable_id().0), live.handle()))
            }));
        self.ordered.sort_unstable_by_key(|&(entity, _)| entity);
        rows.rebuild(columns, &self.ordered, Some(view.now));
        None
    }

    fn patch(&mut self, rows: &mut Rows, view: &View<'_>) -> bool {
        let Some((colliders, transforms)) = view.edits(rows.seen()) else {
            return false;
        };
        let columns = &view.columns;
        if !self.list(columns, colliders, transforms) {
            return false;
        }
        rows.patch(
            columns,
            &self.dirty,
            &mut self.one,
            &mut self.changed,
            view.now,
        )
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

#[cfg(test)]
mod tests;
