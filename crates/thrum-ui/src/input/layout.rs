//! Geometry of the submitted controls and their contact targets.

use crate::{Box2, NodeId};

/// Per-button input policy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Button {
    /// Whether activation is permitted.
    pub enabled: bool,
    /// The part of the picture a pointer reaches it in, for a control that is scrolled partly out
    /// of sight. Keys reach it wherever it is.
    pub within: Option<Box2>,
    /// Explicit neighbours in left, right, up, down order. Where there is none, the nearest control
    /// that way is next.
    pub neighbours: [Option<NodeId>; 4],
    /// Whether those are all it has: a way with none goes nowhere.
    pub settled: bool,
}

impl Default for Button {
    fn default() -> Self {
        Self {
            enabled: true,
            within: None,
            neighbours: [None; 4],
            settled: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Control {
    pub id: NodeId,
    pub bounds: Box2,
    pub button: Button,
    pub scope: Option<NodeId>,
    /// The side of the square a press is given on a smaller control.
    finger: f64,
}

/// The input geometry corresponding to an immutable paint list.
#[derive(Clone, Debug, Default)]
pub struct InputLayout {
    pub(super) controls: Vec<Control>,
    drops: Vec<(Option<NodeId>, NodeId, usize)>,
}

impl InputLayout {
    /// Add a control over those there are, for whoever lays out an interface without a [`Tree`].
    ///
    /// [`Tree`]: crate::Tree
    pub fn add(&mut self, id: NodeId, bounds: Box2, button: Button, scope: Option<NodeId>) {
        self.controls.push(Control {
            id,
            bounds,
            button,
            scope,
            finger: 44.0,
        });
    }

    /// Take a press on a control smaller than this as if it were this large, in the layout's own
    /// units. It is 44 unless set, a fingertip in points.
    pub fn set_finger(&mut self, side: f64) {
        for control in &mut self.controls {
            control.finger = side;
        }
    }

    /// The unrounded drawn box of a visible control.
    pub fn bounds(&self, id: NodeId) -> Option<Box2> {
        self.controls
            .iter()
            .find(|control| control.id == id)
            .map(|control| control.bounds)
    }

    pub(crate) fn add_drop(&mut self, scope: Option<NodeId>, id: NodeId, limit: usize) {
        self.drops.push((scope, id, limit));
    }

    pub(super) fn receiver(&self, scope: Option<NodeId>) -> Option<(NodeId, usize)> {
        self.drops
            .iter()
            .find(|drop| drop.0.is_some() && drop.0 == scope)
            .map(|&(_, id, limit)| (id, limit))
    }

    pub(super) fn eligible(&self, scope: Option<NodeId>, id: NodeId) -> bool {
        self.controls
            .iter()
            .any(|control| control.scope == scope && control.id == id && control.button.enabled)
    }

    pub(super) fn hit(&self, scope: Option<NodeId>, point: [f64; 2]) -> Option<NodeId> {
        self.controls
            .iter()
            .rev()
            .filter(|control| control.scope == scope && in_hit_box(control, point))
            .min_by(|a, b| distance_squared(a, point).total_cmp(&distance_squared(b, point)))
            .map(|control| control.id)
    }

    pub(super) fn contains(&self, id: NodeId, point: [f64; 2]) -> bool {
        self.controls
            .iter()
            .any(|control| control.id == id && in_hit_box(control, point))
    }
}

pub(super) fn hit_edges(control: &Control, axis: usize) -> [f64; 2] {
    let padding = (control.finger - control.bounds.size[axis]).max(0.0) * 0.5;
    let start = control.bounds.origin[axis] - padding;
    let end = control.bounds.origin[axis] + control.bounds.size[axis] + padding;
    [start, end]
}

fn in_hit_box(control: &Control, point: [f64; 2]) -> bool {
    let seen = control.button.within.is_none_or(|within| {
        let end = within.end();
        (0..2).all(|axis| (within.origin[axis]..=end[axis]).contains(&point[axis]))
    });
    seen && (0..2).all(|axis| {
        let [start, end] = hit_edges(control, axis);
        (start..=end).contains(&point[axis])
    })
}

fn distance_squared(control: &Control, point: [f64; 2]) -> f64 {
    let end = control.bounds.end();
    let [x, y] = std::array::from_fn(|axis| {
        (control.bounds.origin[axis] - point[axis])
            .max(point[axis] - end[axis])
            .max(0.0)
    });
    x.mul_add(x, y * y)
}
