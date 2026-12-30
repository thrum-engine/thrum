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
    sim::{RuleBarrier, WorldRead},
};

use super::Body2d;
use crate::{
    Collider2d, Component, Data, Entity, Error, Result,
    data::Stored,
    definition::column::component,
    entity::family::{Climb, Tree},
    prefab::Prepared,
    rule::{
        access::{Bindings, Column},
        params::Context,
    },
    run::edits::{ShapeEdits, ShapeLane},
    transform::Transform,
};

/// A rigid body component beside its collider and transform.
pub(crate) trait Rigid: Component + Copy {
    type Collider: Component + Copy;
    type Transform: Transform;
    /// What to do about a body that cannot be made.
    const REMEDY: &'static str;

    /// What is wrong with an entity's body and collider where they are, if anything.
    fn fault(
        body: Option<Self>,
        collider: Option<Self::Collider>,
        at: Self::Transform,
    ) -> Option<String>;
    /// The body with its shape, mass, place and turn from what it is spawned or replaced on.
    fn shaped_by(self, collider: Self::Collider, at: Self::Transform) -> Self;
    /// The body with the shape and mass of its entity's new collider, where it stood.
    fn reshaped_by(
        self,
        old: Option<Self::Collider>,
        collider: Self::Collider,
        at: Self::Transform,
    ) -> Self;
    /// Whether the body has the shape of this collider.
    fn matches_collider(&self, collider: Self::Collider, at: Self::Transform) -> bool;
    /// Whether a rule put another body in the place of `old`, which has to be shaped.
    fn needs_shaping(&self, old: &Self) -> bool;
    /// Say that a stationary support changed, so that what rests on it wakes.
    fn mark_support_changed(&mut self);
}

/// How a body whose entity is attached to another stands on it: the two transforms that its place
/// in the world was last worked out from. It tells the step a rule's write to the entity from the
/// parent's own motion, whatever the world's place rounds to.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::physics::Seat", "physics::rigid")]
pub(crate) struct Seat<T: Transform> {
    /// What the entity is attached to.
    pub(crate) parent: Entity,
    /// Where that stands in the world.
    pub(crate) onto: T,
    /// The entity's own transform, relative to it.
    pub(crate) own: T,
}

/// What moved a body since its last step.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moved {
    /// A rule wrote the entity's own transform.
    Itself,
    /// What the entity is attached to moved, turned or grew, and the entity went with it.
    WithParent,
    /// The entity was attached or let go, and is in its new place without going there.
    Rehung,
}

impl<T: Transform> Seat<T> {
    /// The entity's place in the world.
    pub(crate) fn place(self) -> T {
        self.onto.compose(self.own)
    }

    /// What moved a body since it stood as `was`. The caller knows whether one that is attached to
    /// nothing has left its place.
    pub(crate) fn moved(was: Option<Self>, now: Option<Self>, left: bool) -> Option<Moved> {
        match (was, now) {
            (None, None) => left.then_some(Moved::Itself),
            (Some(was), Some(now)) if was.parent == now.parent => {
                if was.own.same_place(now.own) {
                    (was.onto != now.onto).then_some(Moved::WithParent)
                } else {
                    Some(Moved::Itself)
                }
            }
            _ => Some(Moved::Rehung),
        }
    }
}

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
            const FLAT: Hooks = Hooks::of::<Body2d>();
            return Some(&FLAT);
        }
        #[cfg(not(thrum_flat))]
        if id == TypeId::of::<crate::Body3d>() {
            const SOLID: Hooks = Hooks::of::<crate::Body3d>();
            return Some(&SOLID);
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

/// What to do about a body that a step cannot move.
pub(crate) const MOVED: &str =
    "Correct the rule that moved the body last, and despawn a body that leaves the level.";
/// What to do about a scene's settings that a step cannot take.
pub(crate) const SETTINGS: &str = "Give the scene's physics, or the rule that changes it, a finite gravity and a report threshold of zero or more.";

/// Refuse a tick that no step can take.
pub(crate) fn refused(
    step: &str,
    entity: Option<Entity>,
    why: &str,
    remedy: &'static str,
) -> Error {
    let step = step.trim_start_matches("thrum::");
    let object = entity.map_or_else(
        || step.to_owned(),
        |entity| format!("{step}, entity {entity}"),
    );
    Error::refused("T0252", object, why, remedy)
}

static TWO: Hooks = Hooks::of::<Body2d>();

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

/// The rule journals changes. Nothing in a projection reads a sibling
/// projection's partly written geometry.
#[derive(Clone, Copy)]
pub(crate) enum Change {
    Born,
    Rehung,
    Component(TypeId),
}

impl ShapeEdits {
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
    rehung: bool,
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
    fn moved(&mut self, entity: Entity, rehung: bool) {
        let row = self.row(entity);
        row.rehung |= rehung;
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
        Change::Rehung => shapes.lane::<B>().moved(entity, true),
        Change::Component(id) if id == TypeId::of::<B>() => {
            shapes.lane::<B>().row(entity).shape = Shaping::Replaced;
        }
        Change::Component(id) if id == TypeId::of::<B::Transform>() => {
            shapes.lane::<B>().moved(entity, false);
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
    } else if bindings.try_read::<B>().is_some()
        && component::<B::Transform>(world, bindings, handle).as_ref()
            != value.downcast_ref::<B::Transform>()
    {
        shapes.lane::<B>().moved(entity, false);
    }
}

/// Each mutable argument contributes only its changed rows. A solver has
/// already written the exact solver state and must never reshape its output.
pub(crate) fn note_written<'a, T: Data>(
    context: &mut Context<'_, '_>,
    rows: impl Iterator<Item = (Entity, Handle, &'a T)>,
) {
    if super::is_step(context.name) {
        return;
    }
    let id = TypeId::of::<T>();
    let Some(hooks) = bodies(context.columns).find(|hooks| {
        id == hooks.collider_id || id == (hooks.body)().type_id || id == (hooks.transform)().type_id
    }) else {
        return;
    };
    let world = context.world.as_ref().expect("rule world").read();
    let shapes = &mut context.candidate.shapes;
    for (entity, handle, value) in rows {
        (hooks.written)(shapes, &world, context.bindings, entity, handle, id, value);
    }
    shapes.name_rule(context.name);
}

impl<B: Rigid> ShapeLane for Affected<B> {
    fn is_empty(&self) -> bool {
        self.rows.is_empty()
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
                self.moved(child, false);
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
                && !change.rehung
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
            if change.shape != Shaping::Born && (change.shape == Shaping::Replaced || change.rehung)
            {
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
