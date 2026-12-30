//! What `Body2d` and `Body3d` share: a body takes its shape, its mass and where it stands from
//! the collider and transform beside it, whenever a rule spawns, edits or replaces one of them.
//!
//! The world's edits reach a kind of body through its [`Hooks`], and a game has the hooks of the
//! bodies it names. So a game with no 3D body links none of the 3D solver.
use std::{
    any::{Any, TypeId},
    collections::HashMap,
};
use thrum_core::{
    Handle,
    sim::{RuleBarrier, WorldRead, WorldTxn},
};

use super::{body::Body2d, motion::Rigid};
use crate::{
    Collider2d, Data, Entity, Error, Result,
    data::Stored,
    definition::column::{Bindings, Column, component},
    entity::family::{Climb, Tree},
    prefab::Prepared,
    transform::Transform,
};

/// Operations belonging to each of the two physics adapters.
pub(crate) struct Hooks {
    pub(crate) collider_id: TypeId,
    pub(crate) body: fn() -> Column,
    pub(crate) collider: fn() -> Column,
    pub(crate) transform: fn() -> Column,
    remedy: &'static str,
    fault: fn(&Prepared) -> Option<String>,
    stage: fn(&mut ShapeEdits, &WorldRead<'_>, &Bindings, Entity, Change),
    written: fn(&mut ShapeEdits, &WorldRead<'_>, &Bindings, Entity, Handle, TypeId, &dyn Any),
}

impl Hooks {
    /// The physics adapters know which registered columns take part.
    pub(crate) fn for_column(id: TypeId) -> Option<&'static Self> {
        if id == TypeId::of::<Body2d>() {
            return Some(&TWO);
        }
        #[cfg(not(thrum_flat))]
        if id == TypeId::of::<crate::Body3d>() {
            return Some(&THREE);
        }
        None
    }

    /// The compiler binds a registered body whenever a rule can write its
    /// transform or collider. Check that binding once before visiting rows.
    /// A polygon in 2D still needs validation when there is no body at all.
    fn for_write(id: TypeId, bindings: &Bindings) -> Option<&'static Self> {
        fn applies<B: Rigid>(id: TypeId, bindings: &Bindings) -> bool {
            let shape = id == TypeId::of::<B>() || id == TypeId::of::<B::Collider>();
            if shape && TypeId::of::<B>() == TypeId::of::<Body2d>() {
                return true;
            }
            (shape || id == TypeId::of::<B::Transform>()) && bindings.try_read::<B>().is_some()
        }

        if applies::<Body2d>(id, bindings) {
            return Some(&TWO);
        }
        #[cfg(not(thrum_flat))]
        if applies::<crate::Body3d>(id, bindings) {
            return Some(&THREE);
        }
        None
    }

    pub(crate) const fn of<B: Rigid>() -> Self {
        Self {
            collider_id: TypeId::of::<B::Collider>(),
            body: Column::of::<B>,
            collider: Column::of::<B::Collider>,
            transform: Column::of::<B::Transform>,
            remedy: B::REMEDY,
            fault: |prefab| {
                let at = prefab.get().unwrap_or(B::Transform::ORIGIN);
                B::fault(prefab.get(), prefab.get(), at)
            },
            stage: stage::<B>,
            written: written::<B>,
        }
    }

    fn refuse(&self, object: impl Into<String>, fault: String) -> Error {
        Error::refused("T0251", object, fault, self.remedy)
    }

    /// Whether a prefab has this body, in space, and leaves its shape to whoever spawns it.
    fn wants_shape(&self, prefab: &Prepared) -> bool {
        self.collider_id != TypeId::of::<Collider2d>()
            && prefab.field((self.body)()).is_some()
            && prefab.field((self.collider)()).is_none()
    }

    /// Refuse a prefab whose body cannot be made.
    fn check_prefab(&self, prefab: &Prepared) -> Result {
        (self.fault)(prefab).map_or(Ok(()), |fault| {
            Err(self.refuse(format!("prefab {}", prefab.name()), fault))
        })
    }

    pub(crate) fn stage(
        &self,
        shapes: &mut ShapeEdits,
        world: &WorldRead<'_>,
        bindings: &Bindings,
        entity: Entity,
        change: Change,
    ) {
        (self.stage)(shapes, world, bindings, entity, change);
    }
}

static TWO: Hooks = Hooks::of::<Body2d>();
#[cfg(not(thrum_flat))]
static THREE: Hooks = Hooks::of::<crate::Body3d>();

/// The bodies of a game with these components. Those in 2D are always among them, since a
/// polygon collider is refused where it has no body.
pub(crate) fn bodies(columns: &[Column]) -> impl Iterator<Item = &'static Hooks> + '_ {
    body_hooks(columns.iter().map(|column| column.type_id))
}

fn body_hooks(ids: impl Iterator<Item = TypeId>) -> impl Iterator<Item = &'static Hooks> {
    let named = ids.filter_map(Hooks::for_column);
    std::iter::once(&TWO).chain(named.filter(|hooks| hooks.collider_id != TWO.collider_id))
}

/// A level can supply a missing 3D collider at placement. Check every
/// other body immediately, even when the game never steps physics.
pub(crate) fn check_prefab(prefab: &Prepared, shaped: bool) -> Result {
    for hooks in body_hooks(prefab.field_columns().map(|column| column.type_id)) {
        if !(shaped && hooks.wants_shape(prefab)) {
            hooks.check_prefab(prefab)?;
        }
    }
    Ok(())
}

/// After placing the imported object even the deferred collider must fit.
#[cfg(not(thrum_flat))]
pub(crate) fn placed_fault(prefab: &Prepared) -> Option<String> {
    body_hooks(prefab.field_columns().map(|column| column.type_id))
        .find_map(|hooks| (hooks.fault)(prefab))
}

/// Consequences of structural and direct edits in one ordered rule.
/// Each dimension supplies a typed buffer only when it is first needed.
#[derive(Default)]
pub(crate) struct ShapeEdits {
    lanes: [Option<Box<dyn ShapeLane>>; 2],
    rule: String,
    settled_rows: usize,
}

trait ShapeLane: Any + Send + Sync {
    fn row_count(&self) -> usize;
    fn clear(&mut self);
    fn settle(
        &mut self,
        barrier: &mut RuleBarrier<'_>,
        bindings: &Bindings,
        tree: &Tree,
        rule: &str,
    ) -> Result;
}

impl ShapeEdits {
    fn for_dimension<L: ShapeLane + Default>(&mut self, rank: usize) -> &mut L {
        let lane = self.lanes[rank].get_or_insert_with(|| Box::new(L::default()));
        (lane.as_mut() as &mut dyn Any)
            .downcast_mut()
            .expect("one solver per dimension")
    }
    pub(crate) fn pending(&self) -> bool {
        self.lanes
            .iter()
            .flatten()
            .any(|lane| lane.row_count() != 0)
    }
    pub(crate) fn name_rule(&mut self, name: &str) {
        if self.pending() && self.rule != name {
            name.clone_into(&mut self.rule);
        }
    }
    pub(crate) fn clear(&mut self) {
        for lane in self.lanes.iter_mut().flatten() {
            lane.clear();
        }
    }
    pub(crate) fn settle(
        &mut self,
        barrier: &mut RuleBarrier<'_>,
        bindings: &Bindings,
        tree: &Tree,
    ) -> Result {
        for lane in self.lanes.iter_mut().flatten() {
            let rows = lane.row_count();
            if rows != 0 {
                self.settled_rows = self.settled_rows.saturating_add(rows);
                lane.settle(barrier, bindings, tree, &self.rule)?;
                lane.clear();
            }
        }
        Ok(())
    }
}

/// The rule journals changes. Nothing in a projection reads a sibling
/// projection's partly written geometry.
#[derive(Clone, Copy)]
pub(crate) enum Change {
    Born,
    Rehung,
    Component(TypeId),
}

impl ShapeEdits {
    /// Each mutable argument contributes only its changed rows. A solver has
    /// already written the exact solver state and must never reshape its output.
    pub(crate) fn note_written<'a, T: Data>(
        &mut self,
        name: &str,
        world: Option<&WorldTxn<'_>>,
        bindings: &Bindings,
        tree: &Tree,
        rows: impl Iterator<Item = (Entity, Handle, &'a T)>,
    ) {
        if crate::definition::steps::is_step(name) {
            return;
        }
        let id = TypeId::of::<T>();
        let Some(hooks) = Hooks::for_write(id, bindings) else {
            return;
        };
        let world = world.expect("rule world").read();
        // A transform-only leaf affects no shape. A sibling projection that
        // changes its body or collider records that edit independently. New
        // attachments and components are staged by the structural edit path.
        let moving = id == (hooks.transform)().type_id;
        let body = (hooks.body)().key;
        let collider = (hooks.collider)().key;
        for (entity, handle, value) in rows {
            if moving
                && tree.children(entity).is_empty()
                && !world.has_component(handle, body)
                && !world.has_component(handle, collider)
            {
                continue;
            }
            (hooks.written)(self, &world, bindings, entity, handle, id, value);
        }
        self.name_rule(name);
    }

    fn lane<B: Rigid>(&mut self) -> &mut Affected<B> {
        self.for_dimension(usize::from(
            TypeId::of::<B::Collider>() != TypeId::of::<Collider2d>(),
        ))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Shaping {
    #[default]
    Existing,
    Born,
    Replaced,
}

#[derive(Default)]
struct ChangeSet {
    shape: Shaping,
    component: bool,
    descend: bool,
}

/// Only an edited collider needs its previous geometry. Preserve first
/// encounter order for diagnostics. Hash tables are used solely for lookup.
struct Affected<B: Rigid> {
    rows: Vec<(Entity, ChangeSet)>,
    index: HashMap<Entity, usize>,
    prior: HashMap<Entity, B::Collider>,
    places: Climb<B::Transform>,
    pending: Vec<Entity>,
}
impl<B: Rigid> Default for Affected<B> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            index: HashMap::new(),
            prior: HashMap::new(),
            places: Climb::default(),
            pending: Vec::new(),
        }
    }
}
impl<B: Rigid> Affected<B> {
    fn row(&mut self, entity: Entity) -> &mut ChangeSet {
        let i = *self.index.entry(entity).or_insert_with(|| {
            let i = self.rows.len();
            self.rows.push((entity, ChangeSet::default()));
            i
        });
        &mut self.rows[i].1
    }
    fn moved(&mut self, entity: Entity) {
        let row = self.row(entity);
        if !std::mem::replace(&mut row.descend, true) {
            self.pending.push(entity);
        }
    }
    fn resized(&mut self, entity: Entity, old: Option<B::Collider>) {
        self.row(entity).component = true;
        if let Some(old) = old {
            self.prior.entry(entity).or_insert(old);
        }
    }
}

fn stage<B: Rigid>(
    shapes: &mut ShapeEdits,
    world: &WorldRead<'_>,
    bindings: &Bindings,
    entity: Entity,
    change: Change,
) {
    if bindings.try_read::<B::Collider>().is_none() && bindings.try_read::<B>().is_none() {
        return;
    }
    match change {
        Change::Born => shapes.lane::<B>().row(entity).shape = Shaping::Born,
        Change::Rehung => shapes.lane::<B>().moved(entity),
        Change::Component(id) if id == TypeId::of::<B>() => {
            shapes.lane::<B>().row(entity).shape = Shaping::Replaced;
        }
        Change::Component(id) if id == TypeId::of::<B::Transform>() => {
            shapes.lane::<B>().moved(entity);
        }
        Change::Component(id) if id == TypeId::of::<B::Collider>() => {
            let old = world
                .handle(entity.stable())
                .and_then(|h| component(world, bindings, h));
            shapes.lane::<B>().resized(entity, old);
        }
        Change::Component(_) => {}
    }
}

fn written<B: Rigid>(
    shapes: &mut ShapeEdits,
    world: &WorldRead<'_>,
    bindings: &Bindings,
    entity: Entity,
    handle: Handle,
    id: TypeId,
    value: &dyn Any,
) {
    if id == TypeId::of::<B>() {
        let new = value.downcast_ref::<B>().expect("body");
        let Some(old) = component::<B>(world, bindings, handle).filter(|old| old != new) else {
            return;
        };
        // A velocity or impulse does not change geometry. If a sibling
        // projection resized the entity, that projection already named it.
        if new.needs_shaping(&old) {
            shapes.lane::<B>().row(entity).shape = Shaping::Replaced;
        }
    } else if id == TypeId::of::<B::Collider>() {
        let old = component::<B::Collider>(world, bindings, handle);
        if old.as_ref() != value.downcast_ref::<B::Collider>() {
            shapes.lane::<B>().resized(entity, old);
        }
    } else if component::<B::Transform>(world, bindings, handle).as_ref()
        != value.downcast_ref::<B::Transform>()
    {
        shapes.lane::<B>().moved(entity);
    }
}

impl<B: Rigid> ShapeLane for Affected<B> {
    fn row_count(&self) -> usize {
        self.rows.len()
    }
    fn clear(&mut self) {
        self.rows.clear();
        self.index.clear();
        self.pending.clear();
        self.prior.clear();
        self.places.clear();
    }
    fn settle(
        &mut self,
        barrier: &mut RuleBarrier<'_>,
        bindings: &Bindings,
        tree: &Tree,
        rule: &str,
    ) -> Result {
        while let Some(parent) = self.pending.pop() {
            for &child in tree.children(parent) {
                self.moved(child);
            }
        }
        for (entity, change) in &self.rows {
            let world = barrier.read();
            let Some(handle) = world.handle(entity.stable()) else {
                continue;
            };
            let body = component::<B>(&world, bindings, handle);
            let collider = component::<B::Collider>(&world, bindings, handle);
            if body.is_none() && collider.is_none() {
                continue;
            }
            let own = |id: Entity| {
                component::<B::Transform>(&world, bindings, world.handle(id.stable())?)
            };
            let at = if tree.parent(*entity).is_none() {
                component::<B::Transform>(&world, bindings, handle).unwrap_or(B::Transform::ORIGIN)
            } else {
                self.places.world(tree, *entity, own)
            };
            let replaced = change.shape != Shaping::Existing;
            if !replaced
                && !self.prior.contains_key(entity)
                && let (Some(body), Some(collider)) = (body, collider)
                && body.matches_collider(collider, at)
            {
                continue;
            }
            // An invalid own scale is diagnosed by the solver at its next step.
            // A vanishing ancestor takes a valid shape out of play until it
            // grows. Component edits must still make a valid body of their own.
            if (change.component || replaced)
                && let Some(why) = B::fault(body, collider, at)
                && !tree.parent(*entity).is_some_and(|_| {
                    let local = own(*entity).unwrap_or(B::Transform::ORIGIN);
                    at.scale().abs() < local.scale().abs()
                        && B::fault(body, collider, local).is_none()
                })
            {
                let action = if change.shape == Shaping::Born {
                    "spawned"
                } else {
                    "edited"
                };
                return Err(Error::refused(
                    "T0251",
                    rule,
                    format!("{action} {why}"),
                    B::REMEDY,
                ));
            }
            let (Some(body), Some(collider)) = (body, collider) else {
                continue;
            };
            let mut next = if replaced {
                body.shaped_by(collider, at)
            } else if self.prior.contains_key(entity) || !body.matches_collider(collider, at) {
                body.reshaped_by(self.prior.get(entity).copied(), collider, at)
            } else {
                body
            };
            if change.shape == Shaping::Replaced {
                next.mark_support_changed();
            }
            if next != body {
                barrier
                    .replace(bindings.write::<B>(), handle, Stored(next))
                    .map_err(|why| Error::invalid(rule, why.to_string()))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod inspection {
    impl super::ShapeEdits {
        pub(crate) const fn settled_rows(&self) -> usize {
            self.settled_rows
        }
    }
}
