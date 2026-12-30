//! The index owns the association between each layer slot and its row.
//! A query can inspect one snapshot. Slot changes and builds stay together.

use std::{collections::BTreeMap, ops::Range};

use thrum_core::Handle;
use thrum_sim3d::{BuildError, Collider, ColliderIndex};

use super::{
    collider::Part,
    geometry::collider_error,
    rows::{Body, Rows},
    standing::{Tracker, View},
};
use crate::{Entity, Layer, Result};

#[derive(Default)]
enum ShapeChange {
    #[default]
    None,
    /// New assignments may put every shape back in the same slot.
    Reassigned,
    /// A shape in an existing slot is known to have changed.
    Replaced,
}

/// One half of a layer: what blocks a move, or what a move passes through.
#[derive(Default)]
pub(super) struct Shapes {
    index: ColliderIndex,
    change: ShapeChange,
    comparisons: usize,
    next: Vec<Collider>,
    /// The body each slot belongs to, by its place in the rows.
    owners: Vec<u32>,
}

impl Shapes {
    pub(super) const fn index(&self) -> &ColliderIndex {
        &self.index
    }

    pub(super) fn owners(&self) -> &[u32] {
        &self.owners
    }

    pub(super) fn body<'a>(&self, rows: &'a Rows, slot: u32) -> &'a Body {
        &rows.bodies()[self.owners[slot as usize] as usize]
    }

    fn clear(&mut self) {
        self.next.clear();
        self.owners.clear();
        self.change = ShapeChange::Reassigned;
    }

    pub(super) fn add(&mut self, body: u32, shape: thrum_sim3d::Shape) {
        self.change = ShapeChange::Reassigned;
        self.next.push(Collider {
            slot: u32::try_from(self.owners.len()).expect("eight parts an entity"),
            shape,
        });
        self.owners.push(body);
    }

    fn replace(&mut self, index: usize, body: &Body, parts: &[Part]) {
        let first = self
            .owners
            .partition_point(|&owner| (owner as usize) < index);
        for (slot, part) in self.next[first..first + parts.len()].iter_mut().zip(parts) {
            let shape = part.placed(body.pose);
            if slot.shape != shape {
                slot.shape = shape;
                self.change = ShapeChange::Replaced;
            }
        }
    }

    /// Keep a solid index untouched when only a sensor moved, and vice versa.
    pub(super) fn settle(&mut self) -> std::result::Result<bool, BuildError> {
        match self.change {
            ShapeChange::None => return Ok(false),
            ShapeChange::Reassigned => {
                self.comparisons = self.comparisons.saturating_add(1);
                if self.index.colliders() == self.next {
                    self.change = ShapeChange::None;
                    return Ok(false);
                }
            }
            ShapeChange::Replaced => {}
        }
        self.index.build(&self.next)?;
        self.change = ShapeChange::None;
        Ok(true)
    }

    /// The slots an entity's parts hold.
    pub(super) fn slots(&self, rows: &Rows, entity: Entity) -> Range<u32> {
        let at = |bound: usize| u32::try_from(bound).expect("indexed slots");
        let key = |&owner: &u32| rows.bodies()[owner as usize].entity;
        at(self.owners.partition_point(|owner| key(owner) < entity))
            ..at(self.owners.partition_point(|owner| key(owner) <= entity))
    }
}

#[derive(Default)]
pub(super) struct LayerRows {
    solid: Shapes,
    sensors: Shapes,
    /// The layer holds a shape of several parts, whose centre can stand outside all of them.
    compound: bool,
    builds: u64,
}

impl LayerRows {
    pub(super) const fn solid(&self) -> &Shapes {
        &self.solid
    }

    pub(super) const fn compound(&self) -> bool {
        self.compound
    }

    pub(super) const fn builds(&self) -> u64 {
        self.builds
    }

    pub(super) fn halves(&self) -> [&Shapes; 2] {
        [&self.solid, &self.sensors]
    }

    fn half(&mut self, sensor: bool) -> &mut Shapes {
        if sensor {
            &mut self.sensors
        } else {
            &mut self.solid
        }
    }

    fn settle(&mut self, rows: &Rows) -> Result<u64> {
        let mut built = false;
        for half in [&mut self.solid, &mut self.sensors] {
            built |= half.settle().map_err(|error| {
                let (BuildError::SlotOrder(slot)
                | BuildError::Triangle(slot)
                | BuildError::InvalidShape(slot, _)) = error;
                let owner = half.owners[slot as usize] as usize;
                collider_error(rows.bodies()[owner].entity, error.to_string())
            })?;
        }
        self.builds += u64::from(built);
        Ok(u64::from(built))
    }
}

#[derive(Default)]
pub(super) struct Snapshot {
    // A failed rebuild can leave earlier layers updated. Retry against each
    // layer before reusing the rows.
    needs_sync: bool,
    rows: Rows,
    layers: BTreeMap<Layer, LayerRows>,
    touched: Vec<Layer>,
    builds: u64,
}

impl Snapshot {
    pub(super) const fn rows(&self) -> &Rows {
        &self.rows
    }

    pub(super) const fn layers(&self) -> &BTreeMap<Layer, LayerRows> {
        &self.layers
    }

    pub(super) const fn builds(&self) -> u64 {
        self.builds
    }

    pub(super) fn matches(&self, view: &View<'_>) -> bool {
        !self.needs_sync && self.rows.seen() == Some(view.now)
    }

    pub(super) fn refresh(
        &mut self,
        tracker: &mut Tracker,
        view: &View<'_>,
        subset: Option<&[(Entity, Handle)]>,
    ) -> Result {
        let changes = tracker.refresh(&mut self.rows, view, subset);
        self.rows.validate()?;
        if let Some(changes) = changes
            && !self.needs_sync
        {
            self.adjust(changes)
        } else {
            self.rebuild()
        }
    }

    /// Assign new layer slots in spawn order when membership or layout changes.
    fn rebuild(&mut self) -> Result {
        self.needs_sync = true;
        for layer in self.layers.values_mut() {
            layer.solid.clear();
            layer.sensors.clear();
            layer.compound = false;
        }
        for (index, body) in self.rows.bodies().iter().enumerate() {
            let layer = self.layers.entry(body.layer).or_default();
            layer.compound |= body.compound();
            let half = layer.half(body.sensor);
            for part in self.rows.parts(body) {
                half.add(
                    u32::try_from(index).expect("one row per entity"),
                    part.placed(body.pose),
                );
            }
        }
        for layer in self.layers.values_mut() {
            self.builds += layer.settle(&self.rows)?;
        }
        self.needs_sync = false;
        Ok(())
    }

    /// The order of bodies and of each half's slots still holds. Replace
    /// just the moved shapes, then index each affected layer once.
    fn adjust(&mut self, changed: &[usize]) -> Result {
        let layers = &mut self.touched;
        self.needs_sync = true;
        layers.clear();
        for &index in changed {
            let body = &self.rows.bodies()[index];
            let layer = self.layers.get_mut(&body.layer).expect("existing layer");
            let half = layer.half(body.sensor);
            half.replace(index, body, self.rows.parts(body));
            layers.push(body.layer);
        }
        layers.sort_unstable();
        layers.dedup();
        for key in layers {
            let layer = self.layers.get_mut(key).expect("affected layer");
            self.builds += layer.settle(&self.rows)?;
        }
        self.needs_sync = false;
        Ok(())
    }
}

#[cfg(test)]
mod inspection {
    impl super::LayerRows {
        pub(in super::super) const fn comparisons(&self) -> (usize, usize) {
            (self.solid.comparisons, self.sensors.comparisons)
        }
    }
}
