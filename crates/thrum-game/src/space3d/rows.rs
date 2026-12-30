//! Rows own collider placement and the contiguous parts of each body.
//! Readers get slices. Only the row owner can change a body's part range.

use std::{cell::RefCell, ops::Range};

use thrum_core::{
    Handle,
    sim::{ChangePoint, ColumnRead, ReadPermit, WorldRead},
};

use super::{
    collider::{Collider3d, Part},
    geometry::collider_error,
};
use crate::{
    Entity, Layer, Num, Result, Rot3, Transform3d, Vec3,
    data::Stored,
    entity::family::{Climb, Tree},
    transform::Transform,
};

/// The only columns a 3D space needs from the world.
#[derive(Clone, Copy)]
pub(crate) struct Input<'a> {
    pub(super) world: &'a WorldRead<'a>,
    pub(super) tree: &'a Tree,
    pub(super) colliders: &'a ReadPermit<Stored<Collider3d>>,
    pub(super) transforms: &'a ReadPermit<Stored<Transform3d>>,
}

impl<'a> Input<'a> {
    pub(crate) const fn new(
        world: &'a WorldRead<'a>,
        tree: &'a Tree,
        colliders: &'a ReadPermit<Stored<Collider3d>>,
        transforms: &'a ReadPermit<Stored<Transform3d>>,
    ) -> Self {
        Self {
            world,
            tree,
            colliders,
            transforms,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Seen {
    pub(super) colliders: ChangePoint<Stored<Collider3d>>,
    pub(super) transforms: ChangePoint<Stored<Transform3d>>,
    pub(super) members: u64,
    pub(super) tree: u64,
}

/// One entity's collider in world space. Its parts are a run of the rows it is held in.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Body {
    pub(super) entity: Entity,
    pub(super) layer: Layer,
    pub(super) sensor: bool,
    /// Where the entity's own transform puts it, under its parent.
    pub(super) position: Vec3,
    pub(super) pose: Transform3d,
    parent: (Rot3, Num),
    pub(super) centre: Vec3,
    /// Distance from the centre to the farthest point.
    pub(super) reach: Num,
    parts: Range<u32>,
}

impl Body {
    pub(super) fn compound(&self) -> bool {
        self.parts.len() > 1
    }

    /// Carry a point of the entity's own path to the path of the shape's centre.
    pub(super) fn world_path_point(&self, local: Vec3) -> Vec3 {
        let (turn, scale) = self.parent;
        self.centre + turn.rotate((local - self.position) * scale)
    }
}

/// Colliders in spawn order.
#[derive(Clone, Debug, Default)]
pub(super) struct Rows {
    seen: Option<Seen>,
    visits: usize,
    rebuilds: usize,
    bodies: Vec<Body>,
    parts: Vec<Part>,
    /// The first collider no query can use, and why.
    fault: Option<(Entity, String)>,
}

impl Rows {
    pub(super) fn bodies(&self) -> &[Body] {
        &self.bodies
    }

    pub(super) const fn seen(&self) -> Option<Seen> {
        self.seen
    }

    pub(super) const fn valid(&self) -> bool {
        self.fault.is_none()
    }

    pub(super) fn validate(&mut self) -> Result {
        if let Some((entity, reason)) = self.fault.take() {
            return Err(collider_error(entity, reason));
        }
        Ok(())
    }

    pub(super) fn clear(&mut self) {
        self.seen = None;
        self.bodies.clear();
        self.parts.clear();
        self.fault = None;
    }

    pub(super) fn find(&self, entity: Entity) -> Option<&Body> {
        self.bodies
            .binary_search_by_key(&entity, |body| body.entity)
            .ok()
            .map(|index| &self.bodies[index])
    }

    pub(super) fn parts(&self, body: &Body) -> &[Part] {
        &self.parts[body.parts.start as usize..body.parts.end as usize]
    }
}

impl Rows {
    pub(super) fn rebuild(
        &mut self,
        columns: &SpaceColumns<'_>,
        entities: &[(Entity, Handle)],
        now: Option<Seen>,
    ) {
        self.clear();
        columns.world.look_at(entities.len());
        self.rebuilds = self.rebuilds.saturating_add(1);
        self.visits = self.visits.saturating_add(entities.len());
        for &(entity, handle) in entities {
            if let Some(body) = columns.body(entity, handle, self) {
                self.bodies.push(body);
            }
        }
        if self.fault.is_none() {
            self.seen = now;
        }
    }

    /// Once the tracker has established a complete write trail, replace
    /// rows in place as long as every layer can keep its existing slots.
    pub(super) fn patch(
        &mut self,
        columns: &SpaceColumns<'_>,
        dirty: &[u32],
        scratch: &mut Self,
        changed: &mut Vec<usize>,
        now: Seen,
    ) -> bool {
        columns.world.look_at(dirty.len());
        self.visits = self.visits.saturating_add(dirty.len());
        for &slot in dirty {
            let Some(live) = columns.world.live_at_slot(slot) else {
                continue;
            };
            let entity = Entity(live.stable_id().0);
            scratch.clear();
            let Some(mut body) = columns.body(entity, live.handle(), scratch) else {
                // Membership and the family tree still match. This slot
                // also had no active collider at the last read.
                continue;
            };
            let Ok(index) = self
                .bodies
                .binary_search_by_key(&entity, |body| body.entity)
            else {
                return false;
            };
            let before = &self.bodies[index];
            if scratch.fault.is_some()
                || before.layer != body.layer
                || before.sensor != body.sensor
                || before.parts.len() != body.parts.len()
            {
                return false;
            }
            body.parts = before.parts.clone();
            if before == &body && self.parts(before) == scratch.parts {
                continue;
            }
            self.parts[body.parts.start as usize..body.parts.end as usize]
                .copy_from_slice(&scratch.parts);
            self.bodies[index] = body;
            changed.push(index);
        }
        self.seen = Some(now);
        true
    }

    /// A newly spawned collider can start moving before the next tick.
    /// Resolve the columns and shared parent poses once for this batch.
    pub(super) fn newborn(&mut self, input: Input<'_>, spawned: &[Entity]) {
        let columns = SpaceColumns::new(input);
        for &entity in spawned {
            let handle = columns
                .world
                .handle(entity.stable())
                .expect("new life in tentative world");
            let Err(index) = self
                .bodies
                .binary_search_by_key(&entity, |body| body.entity)
            else {
                continue;
            };
            if let Some(body) = columns.body(entity, handle, self) {
                self.bodies.insert(index, body);
            }
        }
    }
}

pub(super) struct SpaceColumns<'t> {
    pub(super) world: &'t WorldRead<'t>,
    pub(super) tree: &'t Tree,
    pub(super) colliders: ColumnRead<'t, Stored<Collider3d>>,
    transforms: ColumnRead<'t, Stored<Transform3d>>,
    /// Where what colliders are attached to stands, each worked out once.
    worlds: RefCell<Climb<Transform3d>>,
}

impl<'t> SpaceColumns<'t> {
    pub(super) fn new(input: Input<'t>) -> Self {
        let Input {
            world,
            tree,
            colliders,
            transforms,
        } = input;
        Self {
            world,
            tree,
            colliders: world.column(colliders).expect("declared collider read"),
            transforms: world
                .column(transforms)
                .expect("declared 3D transform read"),
            worlds: RefCell::default(),
        }
    }

    /// Place an entity's collider in the world, adding its parts to the rows.
    fn body(&self, entity: Entity, handle: Handle, out: &mut Rows) -> Option<Body> {
        let collider = &self.colliders.at_slot(handle.slot)?.0;
        if self.tree.is_disabled(entity) {
            return None;
        }
        let local = self
            .transforms
            .at_slot(handle.slot)
            .map_or(Transform3d::ORIGIN, |stored| stored.0);
        let (pose, parent) = if let Some(parent) = self.tree.parent(entity) {
            let worlds = &mut self.worlds.borrow_mut();
            let parent = worlds.world(self.tree, parent, |entity| {
                self.transforms
                    .at_slot(self.world.handle(entity.stable())?.slot)
                    .map(|stored| stored.0)
            });
            (parent.compose(local), (parent.rotation, parent.scale))
        } else {
            (local, (Rot3::IDENTITY, Num::ONE))
        };
        if out.fault.is_none()
            && let Some(reason) = collider.fault()
        {
            out.fault = Some((entity, reason));
        }
        let first = u32::try_from(out.parts.len()).expect("eight parts an entity");
        out.parts.extend_from_slice(collider.parts());
        let last = u32::try_from(out.parts.len()).expect("eight parts an entity");
        let (centre, reach) = extent(collider.parts(), pose);
        Some(Body {
            entity,
            layer: collider.layer(),
            sensor: collider.is_sensor(),
            position: local.position,
            pose,
            parent,
            centre,
            reach,
            parts: first..last,
        })
    }
}

/// The middle of a shape's parts, and the distance from it to their farthest point.
fn extent(parts: &[Part], pose: Transform3d) -> (Vec3, Num) {
    let size = pose.scale.abs();
    if let [one] = parts {
        return (one.centre(pose), one.reach() * size);
    }
    let sum = parts
        .iter()
        .fold(Vec3::ZERO, |sum, part| sum + part.centre(pose));
    let centre = sum / Num::from(parts.len().max(1));
    let reach = parts.iter().fold(Num::ZERO, |far, part| {
        far.max(part.centre(pose).distance(centre) + part.reach() * size)
    });
    (centre, reach)
}

#[cfg(test)]
mod inspection {
    impl super::Rows {
        pub(in super::super) const fn visits(&self) -> usize {
            self.visits
        }

        pub(in super::super) const fn rebuilds(&self) -> usize {
            self.rebuilds
        }
    }
}
