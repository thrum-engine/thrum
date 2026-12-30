//! Typed candidate edits. The engine preflights every operation and bundle
//! before it changes committed storage, then applies the checked batch once.

use std::any::Any;

use crate::{Handle, StableId};

use super::{
    column_store::EntityBundle,
    column_world::{ColumnWorld, EntityWriter, IdIndex, RegisteredWorldError, WorldUndo},
    runtime::access::{StructuralPermit, WritePermit},
    schedule::SystemId,
    snapshot::StructuralChange,
};

type ValueAt<C> = fn(&C, usize) -> &dyn Any;
type ApplyValue = fn(&mut ColumnWorld, usize, Handle, &dyn Any, Option<&mut WorldUndo>);
type Presence = fn(&ColumnWorld, usize, u32) -> bool;
type Fill<C> = fn(&C, usize, &mut EntityWriter<'_>) -> Result<(), RegisteredWorldError>;
type Payload<'a> = &'a (dyn Any + Sync);
type BatchValidate = for<'a> fn(
    &ColumnWorld,
    usize,
    &'a dyn Any,
    &mut EditScratch,
) -> Result<(Payload<'a>, usize), EditError>;
type BatchApply = fn(&mut ColumnWorld, usize, &dyn Any, u64, Option<&mut WorldUndo>);

/// One reusable candidate operation. Values remain in game-owned candidate
/// columns; the edit contains only checked identity and function pointers.
pub struct Edit<C> {
    inner: EditKind<C>,
}

/// Append-only access to this tick's engine-owned operation queue. Callbacks
/// cannot replace or remove operations emitted by an earlier system. The
/// runtime checks each callback's permits before accepting its output.
///
/// Values remain in shared game-owned candidate columns until final preflight;
/// this writer does not freeze payloads or isolate candidate fields by system.
///
/// ```compile_fail
/// use thrum_core::sim::{Edit, EditWriter};
/// fn replace_prior<C>(writer: &mut EditWriter<'_, C>, edit: Edit<C>) {
///     writer[0] = edit;
/// }
/// ```
pub struct EditWriter<'a, C> {
    edits: &'a mut Vec<Edit<C>>,
}

impl<'a, C> EditWriter<'a, C> {
    pub(super) fn new(edits: &'a mut Vec<Edit<C>>) -> Self {
        Self { edits }
    }

    /// Append an operation. A foreign permit refuses the complete tick at the
    /// callback boundary, even if the callback otherwise returns success.
    pub fn push(&mut self, edit: Edit<C>) {
        self.edits.push(edit);
    }
}

/// A typed column write with no borrow of the world or of a game's
/// candidate storage. Only the system with the write permit can prepare it.
#[must_use]
pub struct ComponentWrite {
    handle: Handle,
    component: usize,
    nonce: u64,
    system: SystemId,
    kind: ComponentEditKind,
    apply: ApplyValue,
    present: Presence,
    payload: fn(&dyn Any) -> Option<Payload<'_>>,
}

impl ComponentWrite {
    fn new<T: Send + Sync + 'static>(
        permit: &WritePermit<T>,
        handle: Handle,
        kind: ComponentEditKind,
        apply: ApplyValue,
    ) -> Self {
        Self {
            handle,
            component: permit.component,
            nonce: permit.nonce,
            system: permit.system,
            kind,
            apply,
            present: present::<T>,
            payload: checked::<T>,
        }
    }

    /// Require the component to exist at preflight.
    pub fn replace<T: Clone + Send + Sync + 'static>(
        permit: &WritePermit<T>,
        handle: Handle,
    ) -> Self {
        Self::new(permit, handle, ComponentEditKind::Replace, replace::<T>)
    }

    /// Require the component to be absent at preflight.
    pub fn insert<T: Clone + Send + Sync + 'static>(
        permit: &WritePermit<T>,
        handle: Handle,
    ) -> Self {
        Self::new(permit, handle, ComponentEditKind::Insert, insert::<T>)
    }

    /// Remove an existing component. This operation never reads a value.
    pub fn remove<T: Send + Sync + 'static>(permit: &WritePermit<T>, handle: Handle) -> Self {
        Self::new(permit, handle, ComponentEditKind::Remove, remove::<T>)
    }

    /// Supply the location in the caller's candidate store. The runtime
    /// validates the permit, handle, presence and payload before applying it.
    #[must_use]
    pub fn stage<C>(self, index: usize, value: ValueAt<C>) -> Edit<C> {
        let value = (self.kind != ComponentEditKind::Remove).then_some(value);
        Edit {
            inner: EditKind::Component {
                write: self,
                index,
                value,
            },
        }
    }
}

enum EditKind<C> {
    Component {
        write: ComponentWrite,
        index: usize,
        value: Option<ValueAt<C>>,
    },
    BatchReplace {
        component: usize,
        nonce: u64,
        system: SystemId,
        values: fn(&C) -> &dyn Any,
        validate: BatchValidate,
        apply: BatchApply,
    },
    Despawn {
        handle: Handle,
        nonce: u64,
        system: SystemId,
    },
    Spawn {
        id: StableId,
        nonce: u64,
        system: SystemId,
        index: usize,
        fill: Fill<C>,
    },
}

/// Presence semantics for one typed component edit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ComponentEditKind {
    /// Require an existing component and replace its value.
    Replace,
    /// Require an absent component and add it.
    Insert,
    /// Require an existing component and remove it.
    Remove,
}

/// A candidate batch refused without modifying committed storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditError {
    /// A checked identity, bundle or component preflight failed.
    World(RegisteredWorldError),
    /// An access token belongs to another compiled runtime.
    WrongRuntime,
    /// A callback emitted an edit using another system's declared capability.
    WrongSystem,
    /// Two edits target the same field or structural handle.
    Conflict,
    /// An edit's accessor returned a value of another registered type.
    WrongValueType,
    /// Spawn count exceeds slots returned by validated despawns.
    Capacity,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::World(error) => write!(
                f,
                "A checked identity, bundle or component preflight failed: {error}"
            ),
            Self::WrongRuntime => {
                f.write_str("An access token belongs to another compiled runtime")
            }
            Self::WrongSystem => {
                f.write_str("A callback emitted an edit using another system's declared capability")
            }
            Self::Conflict => f.write_str("Two edits target the same field or structural handle"),
            Self::WrongValueType => {
                f.write_str("An edit's accessor returned a value of another registered type")
            }
            Self::Capacity => {
                f.write_str("Spawn count exceeds slots returned by validated despawns")
            }
        }
    }
}

impl std::error::Error for EditError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::World(error) => Some(error),
            _ => None,
        }
    }
}

fn present<T: Send + Sync + 'static>(world: &ColumnWorld, component: usize, slot: u32) -> bool {
    world.present_at::<T>(component, slot)
}

fn checked<T: Sync + 'static>(value: &dyn Any) -> Option<Payload<'_>> {
    let data: Payload<'_> = value.downcast_ref::<T>()?;
    Some(data)
}

fn replace<T: Clone + Send + Sync + 'static>(
    world: &mut ColumnWorld,
    component: usize,
    handle: Handle,
    value: &dyn Any,
    undo: Option<&mut WorldUndo>,
) {
    let old_tick = undo
        .as_ref()
        .map(|_| world.change_tick_at(component, handle.slot));
    let prior = world.replace_prevalidated(
        component,
        handle.slot,
        value
            .downcast_ref::<T>()
            .expect("prevalidated value type")
            .clone(),
    );
    if let (Some(undo), Some(old_tick)) = (undo, old_tick) {
        undo.record_component(component, handle.slot, old_tick, Some(prior));
    }
}

fn insert<T: Clone + Send + Sync + 'static>(
    world: &mut ColumnWorld,
    component: usize,
    handle: Handle,
    value: &dyn Any,
    undo: Option<&mut WorldUndo>,
) {
    let old_tick = undo
        .as_ref()
        .map(|_| world.change_tick_at(component, handle.slot));
    world.insert_prevalidated(
        component,
        handle.slot,
        value
            .downcast_ref::<T>()
            .expect("prevalidated value type")
            .clone(),
    );
    if let (Some(undo), Some(old_tick)) = (undo, old_tick) {
        undo.record_component::<T>(component, handle.slot, old_tick, None);
    }
}

fn remove<T: Send + Sync + 'static>(
    world: &mut ColumnWorld,
    component: usize,
    handle: Handle,
    _value: &dyn Any,
    undo: Option<&mut WorldUndo>,
) {
    let old_tick = undo
        .as_ref()
        .map(|_| world.change_tick_at(component, handle.slot));
    let prior = world.remove_prevalidated::<T>(component, handle.slot);
    if let (Some(undo), Some(old_tick)) = (undo, old_tick) {
        undo.record_component(component, handle.slot, old_tick, Some(prior));
    }
}

fn validate_batch_replace<'a, T: Clone + Send + Sync + 'static>(
    world: &ColumnWorld,
    component: usize,
    values: &'a dyn Any,
    scratch: &mut EditScratch,
) -> Result<(Payload<'a>, usize), EditError> {
    let rows = values
        .downcast_ref::<Vec<(Handle, T)>>()
        .ok_or(EditError::WrongValueType)?;
    for (handle, value) in rows {
        world
            .validate_profile_value(component, value, handle.slot)
            .map_err(EditError::World)?;
        scratch.validate_component(
            world,
            *handle,
            component,
            ComponentEditKind::Replace,
            || world.present_at::<T>(component, handle.slot),
        )?;
    }
    Ok((rows, rows.len()))
}

fn apply_batch_replace<T: Clone + Send + Sync + 'static>(
    world: &mut ColumnWorld,
    component: usize,
    values: &dyn Any,
    tick: u64,
    undo: Option<&mut WorldUndo>,
) {
    let rows = values
        .downcast_ref::<Vec<(Handle, T)>>()
        .expect("prevalidated batch value type");
    if let Some(undo) = undo {
        let mut writer = undo.batch_writer::<T>(component);
        world.replace_batch_prevalidated(component, rows, tick, |slot, prior, old_tick| {
            writer.push(slot, prior, old_tick);
        });
    } else {
        world.replace_batch_prevalidated(component, rows, tick, |_, _, _| {});
    }
}

impl<C> Edit<C> {
    pub(super) fn system(&self) -> SystemId {
        match self.inner {
            EditKind::Component {
                write: ComponentWrite { system, .. },
                ..
            }
            | EditKind::BatchReplace { system, .. }
            | EditKind::Despawn { system, .. }
            | EditKind::Spawn { system, .. } => system,
        }
    }
    /// Stage a replacement of an existing registered component.
    pub fn replace<T: Clone + Send + Sync + 'static>(
        permit: &WritePermit<T>,
        handle: Handle,
        index: usize,
        value: ValueAt<C>,
    ) -> Self {
        ComponentWrite::replace(permit, handle).stage(index, value)
    }

    /// Stage a homogeneous replacement batch in caller-owned reusable storage.
    /// Every handle is checked with the rest of the tick before any edit applies.
    pub fn replace_batch<T: Clone + Send + Sync + 'static>(
        permit: &WritePermit<T>,
        values: fn(&C) -> &dyn Any,
    ) -> Self {
        Self {
            inner: EditKind::BatchReplace {
                component: permit.component,
                nonce: permit.nonce,
                system: permit.system,
                values,
                validate: validate_batch_replace::<T>,
                apply: apply_batch_replace::<T>,
            },
        }
    }

    /// Stage insertion of one absent registered component.
    pub fn insert<T: Clone + Send + Sync + 'static>(
        permit: &WritePermit<T>,
        handle: Handle,
        index: usize,
        value: ValueAt<C>,
    ) -> Self {
        ComponentWrite::insert(permit, handle).stage(index, value)
    }

    /// Stage removal of one present registered component.
    pub fn remove<T: Send + Sync + 'static>(permit: &WritePermit<T>, handle: Handle) -> Self {
        Self {
            inner: EditKind::Component {
                write: ComponentWrite::remove(permit, handle),
                index: 0,
                value: None,
            },
        }
    }

    /// Stage one checked despawn.
    pub fn despawn(permit: &StructuralPermit, handle: Handle) -> Self {
        Self {
            inner: EditKind::Despawn {
                handle,
                nonce: permit.nonce,
                system: permit.system,
            },
        }
    }

    /// Stage a new registered bundle, filled once at preflight.
    pub fn spawn(permit: &StructuralPermit, id: StableId, index: usize, fill: Fill<C>) -> Self {
        Self {
            inner: EditKind::Spawn {
                id,
                nonce: permit.nonce,
                system: permit.system,
                index,
                fill,
            },
        }
    }
}

/// Membership only. A refusal must name the first conflicting edit in the
/// author's order, so sorting the batch after validation is too late. Keep
/// the world's index bound to peak batch size, and retire only touched keys.
struct BatchIds {
    names: Vec<StableId>,
    index: IdIndex,
}

impl BatchIds {
    fn new() -> Self {
        Self {
            names: Vec::new(),
            index: IdIndex::new(0),
        }
    }

    fn clear(&mut self) {
        for id in self.names.drain(..) {
            self.index.remove(id);
        }
    }

    fn insert(&mut self, id: StableId) -> bool {
        if self.index.get(id).is_some() {
            return false;
        }
        if self.names.len() == self.names.capacity() {
            self.names.reserve(1);
            self.index = IdIndex::new(self.names.capacity());
            for &prior in &self.names {
                self.index.insert(prior, 0);
            }
        }
        self.names.push(id);
        self.index.insert(id, 0);
        true
    }
}

pub(super) struct EditScratch {
    spawn_slots: Vec<u32>,
    marks: Vec<u64>,
    retired: Vec<u64>,
    generation: u64,
    components: usize,
    builders: Vec<EntityBundle>,
    builders_used: usize,
    spawn_ids: BatchIds,
    undo_counts: Vec<usize>,
    /// Always empty. Only its allocation survives the previous preflight.
    spare: Vec<CheckedWrite<'static>>,
}

impl EditScratch {
    pub(super) fn new(capacity: usize, components: usize) -> Self {
        Self {
            spawn_slots: Vec::new(),
            marks: vec![0; capacity.saturating_mul(components)],
            retired: vec![0; capacity],
            generation: 0,
            components,
            builders: Vec::new(),
            builders_used: 0,
            spawn_ids: BatchIds::new(),
            undo_counts: vec![0; components],
            spare: Vec::new(),
        }
    }

    pub(super) fn validate<'a, C>(
        &'a mut self,
        world: &ColumnWorld,
        nonce: u64,
        edits: &'a [Edit<C>],
        candidate: &'a C,
    ) -> Result<ValidatedEdits<'a, C>, EditError> {
        let spare = std::mem::take(&mut self.spare);
        let mut ready = ValidatedEdits {
            scratch: self,
            edits,
            writes: smallvec::SmallVec::from_vec(spare),
            despawns: 0,
        };
        ready.despawns =
            ready
                .scratch
                .preflight(world, nonce, edits, candidate, &mut ready.writes)?;
        Ok(ready)
    }

    fn preflight<'a, C>(
        &mut self,
        world: &ColumnWorld,
        nonce: u64,
        edits: &'a [Edit<C>],
        candidate: &'a C,
        writes: &mut Writes<'a>,
    ) -> Result<usize, EditError> {
        let mut despawns = 0;
        self.undo_counts.fill(0);
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.marks.fill(0);
            self.retired.fill(0);
            self.generation = 1;
        }
        self.builders_used = 0;
        self.spawn_ids.clear();
        self.spawn_slots.clear();
        for edit in edits {
            if let EditKind::Despawn { handle, .. } = &edit.inner {
                world.entity(*handle).map_err(EditError::World)?;
                if world.reusable_after_despawn(*handle) {
                    self.spawn_slots.push(handle.slot);
                }
            }
        }
        // The slots the batch gives back are taken first, then the world's own from the end.
        let mut free = world.free_slots().iter().rev();
        let mut available = world.free_count();
        let mut spawns = 0;
        for edit in edits {
            match &edit.inner {
                EditKind::Component {
                    write,
                    index,
                    value,
                } => {
                    let ComponentWrite {
                        handle,
                        component,
                        nonce: token,
                        kind,
                        present,
                        payload: bind,
                        ..
                    } = write;
                    if *token != nonce {
                        return Err(EditError::WrongRuntime);
                    }
                    self.validate_component(world, *handle, *component, *kind, || {
                        present(world, *component, handle.slot)
                    })?;
                    let payload: Payload<'_> = if let Some(get) = value {
                        let payload =
                            bind(get(candidate, *index)).ok_or(EditError::WrongValueType)?;
                        world
                            .validate_profile_value(*component, payload, handle.slot)
                            .map_err(EditError::World)?;
                        payload
                    } else {
                        &()
                    };
                    writes.push(CheckedWrite::One(write, payload));
                    self.undo_counts[*component] += 1;
                }
                EditKind::BatchReplace {
                    component,
                    nonce: token,
                    values,
                    validate,
                    apply,
                    ..
                } => {
                    if *token != nonce {
                        return Err(EditError::WrongRuntime);
                    }
                    let (payload, count) = validate(world, *component, values(candidate), self)?;
                    writes.push(CheckedWrite::Batch {
                        component: *component,
                        apply: *apply,
                        payload,
                    });
                    self.undo_counts[*component] += count;
                }
                EditKind::Despawn {
                    handle,
                    nonce: token,
                    ..
                } => {
                    if *token != nonce {
                        return Err(EditError::WrongRuntime);
                    }
                    world.entity(*handle).map_err(EditError::World)?;
                    let slot = handle.slot as usize;
                    if self.retired[slot] == self.generation {
                        return Err(EditError::Conflict);
                    }
                    if (0..self.components).any(|component| {
                        self.marks[slot * self.components + component] == self.generation
                    }) {
                        return Err(EditError::Conflict);
                    }
                    self.retired[slot] = self.generation;
                    despawns += 1;
                    available += usize::from(world.reusable_after_despawn(*handle));
                }
                EditKind::Spawn {
                    id,
                    nonce: token,
                    index,
                    fill,
                    ..
                } => {
                    if *token != nonce {
                        return Err(EditError::WrongRuntime);
                    }
                    if world.handle(*id).is_some() || !self.spawn_ids.insert(*id) {
                        return Err(EditError::World(RegisteredWorldError::DuplicateId));
                    }
                    if self.builders_used == self.builders.len() {
                        self.builders.push(world.new_bundle());
                    }
                    let builder = &mut self.builders[self.builders_used];
                    world
                        .prepare_bundle(
                            builder,
                            self.spawn_slots
                                .pop()
                                .or_else(|| free.next().copied())
                                .ok_or(EditError::Capacity)?,
                            |writer| fill(candidate, *index, writer),
                        )
                        .map_err(EditError::World)?;
                    self.builders_used += 1;
                    spawns += 1;
                }
            }
        }
        if spawns > available {
            return Err(EditError::Capacity);
        }
        Ok(despawns)
    }

    fn validate_component(
        &mut self,
        world: &ColumnWorld,
        handle: Handle,
        component: usize,
        kind: ComponentEditKind,
        present: impl FnOnce() -> bool,
    ) -> Result<(), EditError> {
        world.entity(handle).map_err(EditError::World)?;
        let slot = handle.slot as usize;
        if self.retired[slot] == self.generation {
            return Err(EditError::Conflict);
        }
        let mark = slot * self.components + component;
        if self.marks[mark] == self.generation {
            return Err(EditError::Conflict);
        }
        self.marks[mark] = self.generation;
        let exists = present();
        if exists != (kind != ComponentEditKind::Insert) {
            return Err(EditError::World(if exists {
                RegisteredWorldError::DuplicateComponent
            } else {
                RegisteredWorldError::MissingComponent
            }));
        }
        Ok(())
    }
}

/// Resolve the value selected by each accessor exactly once. Accessors see
/// all changes made before the barrier. No accessor runs during commit.
enum CheckedWrite<'a> {
    One(&'a ComponentWrite, Payload<'a>),
    Batch {
        component: usize,
        apply: BatchApply,
        payload: Payload<'a>,
    },
}

type Writes<'a> = smallvec::SmallVec<[CheckedWrite<'a>; 8]>;

/// A successful preflight leases the candidate values and prepared bundles
/// until the caller consumes this batch or abandons it.
#[must_use]
pub(super) struct ValidatedEdits<'a, C> {
    scratch: &'a mut EditScratch,
    edits: &'a [Edit<C>],
    writes: Writes<'a>,
    despawns: usize,
}

impl<C> Drop for ValidatedEdits<'_, C> {
    fn drop(&mut self) {
        if self.writes.spilled() {
            // Keep the allocation on commit and on refusal. An empty
            // collection cannot retain a reference to the candidate.
            // Rust's in-place collect is covered by the wide-edit test.
            let mut rows = std::mem::take(&mut self.writes).into_vec();
            rows.clear();
            self.scratch.spare = rows
                .into_iter()
                .map(|_| unreachable!("the write buffer was cleared"))
                .collect();
        }
    }
}

impl<C> ValidatedEdits<'_, C> {
    pub(super) fn len(&self) -> usize {
        self.edits.len()
    }

    pub(super) fn apply(
        mut self,
        world: &mut ColumnWorld,
        tick: u64,
        journal: &mut Vec<StructuralChange>,
        mut undo: Option<&mut WorldUndo>,
    ) {
        let scratch = &mut *self.scratch;
        let edits = self.edits;
        let despawns = self.despawns;
        let at_boundary = undo.as_ref().is_some_and(|undo| undo.rule_boundaries);
        if let Some(undo) = undo.as_deref_mut() {
            let structural = despawns + scratch.builders_used;
            undo.reserve_for(
                &scratch.undo_counts,
                structural,
                if at_boundary { structural } else { despawns },
            );
        }
        if !at_boundary {
            journal.clear();
            world.begin_tick();
            if let Some(undo) = undo.as_ref() {
                undo.visit_changed_components(|component, slot| {
                    world.mark_changed(component, world.handle_at(slot), tick);
                });
            }
        }
        for write in self.writes.drain(..) {
            match write {
                CheckedWrite::One(target, payload) => {
                    (target.apply)(
                        world,
                        target.component,
                        target.handle,
                        payload,
                        undo.as_deref_mut(),
                    );
                    world.mark_changed(target.component, target.handle, tick);
                }
                CheckedWrite::Batch {
                    component,
                    apply,
                    payload,
                } => {
                    apply(world, component, payload, tick, undo.as_deref_mut());
                }
            }
        }
        for edit in edits {
            if let EditKind::Despawn { handle, .. } = &edit.inner {
                if let Some(undo) = undo.as_deref_mut() {
                    world
                        .despawn_into_undo(*handle, undo)
                        .expect("whole batch prevalidated");
                } else {
                    world.despawn(*handle).expect("whole batch prevalidated");
                }
                world.mark_structural(handle.slot);
                journal.push(StructuralChange::Despawn(*handle));
            }
        }
        let mut spawn = 0;
        for edit in edits {
            if let EditKind::Spawn { id, .. } = &edit.inner {
                if let Some(undo) = undo.as_deref_mut() {
                    undo.record_spawn(world, world.next_free_slot());
                }
                let handle = world
                    .spawn_prepared(*id, &mut scratch.builders[spawn], tick)
                    .expect("whole batch prevalidated");
                world.mark_structural(handle.slot);
                journal.push(StructuralChange::Spawn(handle));
                spawn += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BatchIds, StableId};

    #[test]
    fn spawn_scratch_keeps_every_duplicate_through_growth_and_resets_after_a_refusal() {
        let mut ids = BatchIds::new();
        for n in 0..10_000 {
            assert!(ids.insert(StableId(n)));
            assert!(!ids.insert(StableId(n / 2)));
        }
        let buffer = ids.names.as_ptr();
        ids.clear();
        for n in (0..10_000).rev() {
            assert!(ids.insert(StableId(n)));
            assert!(!ids.insert(StableId(n)));
        }
        assert_eq!(buffer, ids.names.as_ptr());
    }
}
