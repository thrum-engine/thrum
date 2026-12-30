//! Body ranks in stable ID order and the range of placed collider slots for each rank.
//! A refused placement leaves the installed index and its slot identities together.
use super::input::StepError;
use crate::{BodyEntry, BodyKind, Contacts};
use std::ops::Range;
use thrum_core::StableId;
use thrum_sim3d::{Collider, ColliderIndex, PartSlot, PlacedPart};

#[derive(Default)]
pub(super) struct Ranks {
    /// Body indices in identity order. A body's place here is its rank.
    order: Vec<usize>,
    /// Identities, by rank.
    ids: Vec<StableId>,
    placed_scratch: Vec<PlacedPart>,
    index: ColliderIndex,
    placement: Placement,
    next_placement: Placement,
    /// Whether each body, by rank, rests just as the last step left it.
    undisturbed: Vec<bool>,
    /// How many bodies the last step left at rest are gone, changed or replaced.
    disturbed: usize,
    /// Whether each body, by rank, is dynamic.
    dynamic: Vec<bool>,
}

/// Every body's parts where they stand, as the index holds them.
#[derive(Default)]
pub(super) struct Placement {
    pub(super) colliders: Vec<Collider>,
    pub(super) slots: Vec<PartSlot>,
    /// Rank of the body that owns each slot.
    pub(super) slot_ranks: Vec<usize>,
    /// First slot of each body, by rank, and past the last.
    pub(super) starts: Vec<usize>,
}

impl Ranks {
    pub(super) fn order(&self) -> &[usize] {
        &self.order
    }
    pub(super) fn ids(&self) -> &[StableId] {
        &self.ids
    }
    pub(super) fn dynamic(&self) -> &[bool] {
        &self.dynamic
    }
    pub(super) fn undisturbed(&self) -> &[bool] {
        &self.undisturbed
    }
    pub(super) fn disturbed(&self) -> usize {
        self.disturbed
    }
    pub(super) fn index(&self) -> &ColliderIndex {
        &self.index
    }
    pub(super) fn placement(&self) -> &Placement {
        &self.placement
    }

    pub(super) fn rebuild_index(&mut self, bodies: &[BodyEntry]) -> Result<(), StepError> {
        self.order_bodies(bodies)?;
        self.undisturbed.clear();
        self.undisturbed.resize(bodies.len(), false);
        self.refuse_invalid(bodies)?;
        self.place(bodies)
    }

    pub(super) fn part_range(&self, rank: usize) -> Range<usize> {
        self.placement.starts[rank]..self.placement.starts[rank + 1]
    }

    /// Put the bodies in identity order and refuse a repeated one.
    pub(super) fn order_bodies(&mut self, bodies: &[BodyEntry]) -> Result<(), StepError> {
        self.order.clear();
        self.order.extend(0..bodies.len());
        self.order.sort_unstable_by_key(|&index| bodies[index].id);
        self.ids.clear();
        self.ids
            .extend(self.order.iter().map(|&index| bodies[index].id));
        self.note_kinds(bodies);
        for pair in self.ids.windows(2) {
            if pair[0] == pair[1] {
                return Err(StepError::Duplicate(pair[0]));
            }
        }
        Ok(())
    }

    /// Find which bodies rest as the last step left them. A body says nothing of this itself: one
    /// that a step left at rest elsewhere, or under another identity, is new here.
    pub(super) fn validate_against_last(
        &mut self,
        bodies: &[BodyEntry],
        contacts: &Contacts,
    ) -> Result<(), StepError> {
        self.undisturbed.clear();
        let mut left = contacts.left.iter().peekable();
        for &index in &self.order {
            let entry = &bodies[index];
            while left.next_if(|left| left.id < entry.id).is_some() {}
            let as_left = left.next_if(|left| left.id == entry.id) == Some(entry);
            self.undisturbed.push(as_left && entry.body.rests());
        }
        let still = self.undisturbed.iter().filter(|&&still| still).count();
        self.disturbed = contacts.left.len() - still;
        self.refuse_invalid(bodies)
    }

    fn refuse_invalid(&self, bodies: &[BodyEntry]) -> Result<(), StepError> {
        for (&index, &undisturbed) in self.order.iter().zip(&self.undisturbed) {
            let entry = &bodies[index];
            // What rests as a step left it was valid then.
            if !undisturbed && !entry.body.is_valid() {
                return Err(StepError::Body(entry.id));
            }
        }
        Ok(())
    }

    /// Place every body's parts, and rebuild the index if any stands elsewhere than it holds.
    pub(super) fn place(&mut self, bodies: &[BodyEntry]) -> Result<(), StepError> {
        let next = &mut self.next_placement;
        next.colliders.clear();
        next.slots.clear();
        next.slot_ranks.clear();
        next.starts.clear();
        for (rank, &index) in self.order.iter().enumerate() {
            let entry = &bodies[index];
            let body = &entry.body;
            self.placed_scratch.clear();
            body.shape()
                .place_parts(body.position, body.turn, &mut self.placed_scratch)
                .map_err(|_| StepError::Body(entry.id))?;
            next.starts.push(next.colliders.len());
            for &part in &self.placed_scratch {
                let slot = u32::try_from(next.colliders.len()).expect("placed part count fits u32");
                next.colliders.push(Collider {
                    slot,
                    shape: part.shape,
                });
                next.slots.push(PartSlot {
                    body_id: entry.id,
                    part_id: part.part_id,
                });
                next.slot_ranks.push(rank);
            }
        }
        next.starts.push(next.colliders.len());
        if next.colliders != self.placement.colliders {
            self.index
                .build(&next.colliders)
                .map_err(|error| match error {
                    thrum_sim3d::BuildError::SlotOrder(slot)
                    | thrum_sim3d::BuildError::Triangle(slot)
                    | thrum_sim3d::BuildError::InvalidShape(slot, _) => {
                        StepError::Body(next.slots[slot as usize].body_id)
                    }
                })?;
        }
        std::mem::swap(&mut self.placement, &mut self.next_placement);
        Ok(())
    }

    /// Note which bodies can be pushed.
    fn note_kinds(&mut self, bodies: &[BodyEntry]) {
        self.dynamic.clear();
        let kinds = self.order.iter().map(|&index| bodies[index].body.kind());
        self.dynamic
            .extend(kinds.map(|kind| kind == BodyKind::Dynamic));
    }
}
