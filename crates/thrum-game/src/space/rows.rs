//! World-space placement reads just the three declared columns. A batch
//! shares its cache of resolved parent transforms.

use std::cell::RefCell;

use thrum_core::{
    Handle,
    sim::{ColumnRead, ReadPermit, WorldRead},
};
use thrum_sim2d::{Circle, Shape};

use super::{
    collider::{Collider2d, Geometry},
    coordinates::planar,
};
use crate::{
    Angle, Entity, Num, Transform2d, Transform3d, Vec2,
    data::Stored,
    entity::family::{Climb, Tree},
    transform::Transform,
    vec2,
};

#[derive(Clone, Copy)]
pub(crate) struct Input<'a> {
    pub(super) world: &'a WorldRead<'a>,
    pub(super) tree: &'a Tree,
    pub(super) colliders: &'a ReadPermit<Stored<Collider2d>>,
    pub(super) two: &'a ReadPermit<Stored<Transform2d>>,
    pub(super) three: &'a ReadPermit<Stored<Transform3d>>,
}

impl<'a> Input<'a> {
    pub(crate) const fn new(
        world: &'a WorldRead<'a>,
        tree: &'a Tree,
        colliders: &'a ReadPermit<Stored<Collider2d>>,
        two: &'a ReadPermit<Stored<Transform2d>>,
        three: &'a ReadPermit<Stored<Transform3d>>,
    ) -> Self {
        Self {
            world,
            tree,
            colliders,
            two,
            three,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Body {
    pub(super) entity: Entity,
    pub(super) centre: Vec2,
    pub(super) position: Vec2,
    parent_turn: Angle,
    parent_scale: Num,
    pub(super) collider: Collider2d,
}

impl Body {
    pub(super) fn shape(self) -> Shape {
        self.collider.shape(self.centre)
    }

    pub(super) fn world_path_point(self, local: Vec2) -> Vec2 {
        self.centre
            + self
                .parent_turn
                .rotate((local - self.position) * self.parent_scale)
    }

    pub(super) fn circle(self, slot: u32) -> Circle {
        let radius = match self.collider.geometry.queried() {
            Geometry::Circle(radius) => radius,
            Geometry::Rect(half) => half.length().max(half.x.abs()).max(half.y.abs()),
            Geometry::Capsule(radius, half) => radius + half,
            Geometry::Polygon(..) => unreachable!("a queried polygon is its bounding circle"),
        };
        Circle {
            slot,
            centre: planar(self.centre),
            radius: radius.0,
        }
    }
}

pub(super) struct SpaceColumns<'t> {
    world: &'t WorldRead<'t>,
    tree: &'t Tree,
    pub(super) colliders: ColumnRead<'t, Stored<Collider2d>>,
    two: ColumnRead<'t, Stored<Transform2d>>,
    three: ColumnRead<'t, Stored<Transform3d>>,
    /// Where what colliders are attached to stands, each worked out once.
    worlds: RefCell<(Climb<Transform2d>, Climb<Transform3d>)>,
}

impl<'t> SpaceColumns<'t> {
    pub(super) fn new(input: Input<'t>) -> Self {
        let Input {
            world,
            tree,
            colliders,
            two,
            three,
        } = input;
        Self {
            world,
            tree,
            colliders: world.column(colliders).expect("declared collider read"),
            two: world.column(two).expect("declared 2D transform read"),
            three: world.column(three).expect("declared 3D transform read"),
            worlds: RefCell::default(),
        }
    }

    pub(super) fn body(&self, entity: Entity, handle: Handle) -> Option<Body> {
        let mut collider = self.colliders.at_slot(handle.slot)?.0;
        if self.tree.is_disabled(entity) {
            return None;
        }
        let offset = collider.offset;
        let parent = self.tree.parent(entity);
        let mut parent_turn = Angle::ZERO;
        let mut parent_scale = Num::ONE;
        let (position, centre, scale) = if let Some(local) = self.two.at_slot(handle.slot) {
            let at = if let Some(parent) = parent {
                let worlds = &mut self.worlds.borrow_mut().0;
                let parent = worlds.world(self.tree, parent, |entity| {
                    self.two
                        .at_slot(self.world.handle(entity.stable())?.slot)
                        .map(|stored| stored.0)
                });
                parent_turn = parent.turn;
                parent_scale = parent.scale;
                parent.compose(local.0)
            } else {
                local.0
            };
            (
                local.0.position,
                at.position + at.turn.rotate(offset * at.scale),
                at.scale,
            )
        } else if let Some(local) = self.three.at_slot(handle.slot) {
            let at = if parent.is_some() {
                let worlds = &mut self.worlds.borrow_mut().1;
                worlds.world(self.tree, entity, |entity| {
                    self.three
                        .at_slot(self.world.handle(entity.stable())?.slot)
                        .map(|stored| stored.0)
                })
            } else {
                local.0
            };
            (
                vec2(local.0.position.x, local.0.position.z),
                vec2(at.position.x, at.position.z) + collider.shift_on(at),
                at.scale,
            )
        } else {
            (Vec2::ZERO, offset, Num::ONE)
        };
        collider.geometry = collider.geometry.scaled(scale);
        Some(Body {
            entity,
            centre,
            position,
            parent_turn,
            parent_scale,
            collider,
        })
    }
}
