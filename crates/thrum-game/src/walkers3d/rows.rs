//! The three disjoint sets the movement and perception passes borrow.
use super::{actor::Walker3d, senses::Senses3d};
use crate::{
    Body3d, Collider3d, Entity, Family, Query, QueryData, Transform3d, Vec3, Without,
    entity::family::Climb,
    transform::{MIN_PARENT_SCALE, Transform as _},
};

/// The step's walkers, whose references each have a lifetime of their own.
type Row<'a, 'b, 'c, 'd, 'e> = (
    Entity,
    &'a mut Walker3d,
    &'b mut Transform3d,
    &'c Collider3d,
    Option<&'d Body3d>,
    Option<&'e mut Senses3d>,
);
pub(super) type WalkerRows<'t, 'a, 'b, 'c, 'd, 'e> = Query<'t, Row<'a, 'b, 'c, 'd, 'e>>;
type Read<'a> = <Row<'a, 'a, 'a, 'a, 'a> as QueryData>::Read<'a>;
type Write<'a> = <Row<'a, 'a, 'a, 'a, 'a> as QueryData>::Item<'a>;

/// Every pass must see the same rows in the same order. A walker whose parent
/// shrank away is absent until its parent has a frame we can place it on again.
pub(super) struct Walkers<'t, 'a, 'b, 'c, 'd, 'e> {
    rows: WalkerRows<'t, 'a, 'b, 'c, 'd, 'e>,
    away: Vec<Entity>,
}

/// Both lists are in entity order. Advance in step with the rows instead of searching per walker.
fn present(away: &mut &[Entity], who: Entity) -> bool {
    if away.first() == Some(&who) {
        *away = &away[1..];
        return false;
    }
    true
}

impl Walkers<'_, '_, '_, '_, '_, '_> {
    /// Even a suspended walker must have a valid capsule of its own.
    pub(super) fn all(&self) -> impl Iterator<Item = (bool, Read<'_>)> {
        let mut away = self.away.as_slice();
        self.rows
            .iter()
            .map(move |row| (present(&mut away, row.0), row))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = Read<'_>> {
        self.all().filter_map(|(here, row)| here.then_some(row))
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = Write<'_>> {
        let mut away = self.away.as_slice();
        self.rows
            .iter_mut()
            .filter(move |(who, ..)| present(&mut away, *who))
    }

    pub(super) fn get(&self, who: Entity) -> Option<Read<'_>> {
        if self.away.binary_search(&who).is_ok() {
            return None;
        }
        self.rows.get(who)
    }
}

/// Everything else with a collider.
pub(super) type Others<'t, 'a, 'b, 'c> =
    Query<'t, (Entity, &'a Transform3d, &'b Collider3d, Option<&'c Body3d>), Without<Walker3d>>;

/// Whoever has senses and does not walk, such as a camera on a wall.
pub(super) type Watchers<'t, 'a, 'b, 'c> = Query<
    't,
    (
        Entity,
        &'a Transform3d,
        &'b mut Senses3d,
        Option<&'c Collider3d>,
    ),
    Without<Walker3d>,
>;

/// Steering and perception both use world poses. Only the buffered walker rows change
/// coordinates. Family still reads the original local transforms throughout this rule.
#[derive(Default)]
pub(super) struct Attachments {
    children: Vec<Entity>,
    away: Vec<Entity>,
    places: Climb<Transform3d>,
}

impl Attachments {
    /// Resolve a target once even when a whole crowd follows the same child.
    pub(super) fn position(
        &mut self,
        family: &Family<'_>,
        places: &Query<'_, &Transform3d, Without<Walker3d>>,
        who: Entity,
    ) -> Option<Vec3> {
        let own = places.get(who)?;
        let at = if family.parent(who).is_none() {
            *own
        } else {
            self.places
                .world(family.tree(), who, |entity| family.own3d(entity))
        };
        Some(at.position)
    }

    pub(super) fn in_world<'t, 'a, 'b, 'c, 'd, 'e>(
        &mut self,
        mut rows: WalkerRows<'t, 'a, 'b, 'c, 'd, 'e>,
        family: &Family<'_>,
    ) -> Walkers<'t, 'a, 'b, 'c, 'd, 'e> {
        self.children.clear();
        self.places.clear();
        let mut away = std::mem::take(&mut self.away);
        away.clear();
        if family.tree().attached() {
            for (who, _, at, ..) in &mut rows {
                let Some(parent) = family.parent(who) else {
                    continue;
                };
                let onto = self
                    .places
                    .world(family.tree(), parent, |entity| family.own3d(entity));
                if onto.scale.abs() < MIN_PARENT_SCALE {
                    away.push(who);
                    continue;
                }
                self.children.push(who);
                at.replace(onto.compose(at.pose()));
            }
        }
        Walkers { rows, away }
    }

    /// The parent may have walked too. Apply its result first, including across links
    /// that do not walk. Avoid rounding an untouched field through an inverse transform.
    pub(super) fn localize(
        &mut self,
        walkers: Walkers<'_, '_, '_, '_, '_, '_>,
        family: &Family<'_>,
    ) {
        let Walkers { mut rows, away } = walkers;
        self.away = away;
        self.places.clear();
        for &child in &self.children {
            self.places.answer(family.tree(), child, |who, parent| {
                let Some((_, _, at, ..)) = rows
                    .get_mut(who)
                    .filter(|_| self.away.binary_search(&who).is_err())
                else {
                    let own = family.own3d(who).unwrap_or(Transform3d::ORIGIN);
                    return parent.map_or(own, |onto| onto.compose(own));
                };
                let Some(onto) = parent else { return at.pose() };
                let mut own = family.own3d(who).expect("a walker has a transform");
                let was = onto.compose(own);
                if !was.same_place(at.pose()) {
                    let local = onto.local(at.pose());
                    if was.position != at.position {
                        own.position = local.position;
                    }
                    if was.rotation != at.rotation {
                        own.rotation = local.rotation;
                    }
                }
                at.replace(own);
                onto.compose(own)
            });
        }
    }
}
