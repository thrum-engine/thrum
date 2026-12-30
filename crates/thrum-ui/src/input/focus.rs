//! Selection and navigation inside one open scope.

use super::layout::{Control, InputLayout};
use crate::NodeId;
use std::time::Duration;

/// The four directions a control can name a neighbour in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Toward the left.
    Left,
    /// Toward the right.
    Right,
    /// Toward the top.
    Up,
    /// Toward the bottom.
    Down,
}

/// Input policy of a scope node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    /// Preferred control on entry and when focus is invalidated.
    pub initial: Option<NodeId>,
    /// Interrupt and suspend game contacts while the scope is open.
    pub exclusive: bool,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            initial: None,
            exclusive: true,
        }
    }
}

#[derive(Clone)]
pub(super) struct OpenScope {
    pub(super) id: NodeId,
    pub(super) policy: Scope,
    focus: Option<NodeId>,
    pub(super) armed_at: Duration,
}

impl OpenScope {
    pub(super) const fn new(id: NodeId, policy: Scope, armed_at: Duration) -> Self {
        Self {
            id,
            policy,
            armed_at,
            focus: None,
        }
    }

    pub(super) const fn focus(&self) -> Option<NodeId> {
        self.focus
    }

    pub(super) fn set(&mut self, shown: &InputLayout, id: Option<NodeId>) {
        if id.is_none_or(|id| shown.eligible(Some(self.id), id)) {
            self.focus = id;
        }
    }

    pub(super) fn reconcile(&mut self, shown: &InputLayout, successor: Option<NodeId>) {
        let id = Some(self.id);
        self.focus = self
            .focus
            .filter(|focus| shown.eligible(id, *focus))
            .or_else(|| {
                self.policy
                    .initial
                    .filter(|focus| shown.eligible(id, *focus))
            })
            .or(successor)
            .or_else(|| {
                let controls = shown.controls.iter().filter(|control| control.scope == id);
                let next = controls
                    .clone()
                    .skip_while(|control| Some(control.id) != self.focus)
                    .skip(1)
                    .chain(controls)
                    .find(|control| control.button.enabled);
                next.map(|control| control.id)
            });
    }

    pub(super) fn adjacent(&self, shown: &InputLayout, forward: bool) -> Option<NodeId> {
        let controls = shown
            .controls
            .iter()
            .filter(|control| control.scope == Some(self.id) && control.button.enabled);
        if forward {
            adjacent(controls, self.focus)
        } else {
            adjacent(controls.rev(), self.focus)
        }
    }

    pub(super) fn direction(&self, shown: &InputLayout, direction: Direction) -> Option<NodeId> {
        let current = shown
            .controls
            .iter()
            .find(|control| Some(control.id) == self.focus)?;
        let index = direction as usize;
        if let Some(id) = current.button.neighbours[index]
            && shown.eligible(current.scope, id)
        {
            return Some(id);
        }
        if current.button.settled {
            return None;
        }
        let axis = index / 2;
        let cross = 1 - axis;
        let forwards = index % 2 == 1;
        let start = current.bounds.origin;
        let end = current.bounds.end();
        let centre = centre(current);
        shown
            .controls
            .iter()
            .filter(|candidate| candidate.scope == current.scope && candidate.button.enabled)
            .filter_map(|candidate| {
                let other = self::centre(candidate);
                if (forwards && other[axis] <= centre[axis])
                    || (!forwards && other[axis] >= centre[axis])
                {
                    return None;
                }
                let near = candidate.bounds.origin;
                let far = candidate.bounds.end();
                let gap = if forwards {
                    near[axis] - end[axis]
                } else {
                    start[axis] - far[axis]
                };
                let offset = (other[cross] - centre[cross]).abs();
                let overlaps = far[cross] >= start[cross] && near[cross] <= end[cross];
                let gap = gap.max(0.0);
                Some((
                    !overlaps,
                    if overlaps {
                        gap
                    } else {
                        2.0f64.mul_add(offset, gap)
                    },
                    offset,
                    candidate.id,
                ))
            })
            .min_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.1.total_cmp(&b.1))
                    .then(a.2.total_cmp(&b.2))
            })
            .map(|candidate| candidate.3)
    }
}

fn adjacent<'a>(
    mut controls: impl Iterator<Item = &'a Control>,
    focus: Option<NodeId>,
) -> Option<NodeId> {
    let first = controls.next()?.id;
    if Some(first) != focus {
        controls.find(|control| Some(control.id) == focus);
    }
    Some(controls.next().map_or(first, |control| control.id))
}

fn centre(control: &Control) -> [f64; 2] {
    std::array::from_fn(|axis| control.bounds.size[axis].mul_add(0.5, control.bounds.origin[axis]))
}
