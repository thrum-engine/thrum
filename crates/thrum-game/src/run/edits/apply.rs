//! Submit the rule's ordered changes after its journal has closed.
use super::{
    Changes, Entities, FamilyEdit, Reparent, ShapeEdits, TransformChange, capacity_error, family,
};
use crate::{
    Entity, Error, Result, Transform2d, Transform3d,
    data::Stored,
    definition::column::{Bindings, Column, ComponentChange, component},
    execution::params::{Context, Param, ParameterList, ReadContext},
    physics::Change as BodyChange,
    prefab::Pose,
    runtime::{Candidate, spawn_edit},
    transform::{Transform, preserve},
};
use std::{any::TypeId, sync::Arc};
use thrum_core::sim::{Edit, EditWriter, StructuralPermit, WorldRead};

impl Changes {
    #[cfg(feature = "dev")]
    pub(crate) fn finish_dev(
        &mut self,
        candidate: &mut Candidate,
        world: &WorldRead<'_>,
        bindings: &Bindings,
        columns: &[Column],
    ) -> Result {
        self.apply_family(candidate, world, bindings)?;
        self.check(
            world,
            bindings,
            columns,
            "dev edit",
            &candidate.state,
            &mut candidate.shapes,
        )?;
        self.family_edits.clear();
        candidate.state.next_entity = self.next_entity;
        Ok(())
    }
    pub(crate) fn prepare_player_edits(
        &mut self,
        candidate: &Candidate,
        entities: &crate::runtime::LiveDirectory,
        capacity: usize,
    ) {
        self.prefabs.clone_from(&candidate.prefabs);
        self.staging.clone_from(&candidate.staging);
        self.next_entity = candidate.state.next_entity;
        self.pool.clone_from(&candidate.edit_pool);
        self.world_capacity = capacity;
        self.family.bind_candidate(candidate, entities);
        self.prepare_prefab_buffers();
    }

    pub(crate) fn finish_player_edits(context: &mut Context<'_, '_>) -> Result {
        context.changes.family.release_tree();
        Entities::write(&mut Self::default(), context)
    }
    fn check(
        &mut self,
        world: &WorldRead<'_>,
        bindings: &Bindings,
        columns: &[Column],
        rule: &str,
        state: &crate::runtime::AuthorityState,
        shapes: &mut ShapeEdits,
    ) -> Result {
        #[cfg(thrum_flat)]
        let _ = state;
        let mut unknown: Vec<&'static str> = Vec::new();
        #[cfg(not(thrum_flat))]
        let [mut walks, mut hangs] = [false; 2];
        let mut check = |column: Column| {
            #[cfg(not(thrum_flat))]
            {
                hangs |= column.type_id == TypeId::of::<crate::Door3d>();
                walks |= column.type_id == TypeId::of::<crate::Walker3d>()
                    || column.type_id == TypeId::of::<crate::Senses3d>();
            }
            if !columns.iter().any(|known| known.key == column.key) {
                unknown.push(column.name);
            }
        };
        for (_, value) in &self.spawns {
            value.columns(&mut check);
        }
        for (_, change) in &self.sets {
            check(change.column());
        }
        if !unknown.is_empty() {
            self.leave_out(rule, unknown)?;
            let known = |column: Column| columns.iter().any(|known| known.key == column.key);
            self.sets.retain(|(_, change)| known(change.column()));
        }
        #[cfg(not(thrum_flat))]
        if walks
            && state
                .resource::<crate::walkers3d::WalkersGround3d>()
                .is_none()
        {
            return Err(crate::walkers3d::unstepped(rule));
        }
        #[cfg(not(thrum_flat))]
        if hangs
            && state
                .resource::<crate::definition::steps::spatial::Hung>()
                .is_none()
        {
            return Err(crate::definition::door::unstepped(rule));
        }
        for hooks in crate::physics::bodies(columns) {
            for &(entity, _) in &self.spawns {
                hooks.stage(shapes, world, bindings, entity, BodyChange::Born);
            }
            for (entity, change) in &self.sets {
                hooks.stage(
                    shapes,
                    world,
                    bindings,
                    *entity,
                    BodyChange::Component(change.column().type_id),
                );
            }
            for edit in &self.family_edits {
                if let FamilyEdit::Move(entity, _, _, _) = edit {
                    hooks.stage(shapes, world, bindings, *entity, BodyChange::Rehung);
                }
            }
        }
        shapes.name_rule(rule);
        let real_despawns = self
            .despawns
            .iter()
            .filter(|id| world.handle(id.stable()).is_some())
            .count();
        if world.capacity() - self.family.len() + real_despawns < self.spawns.len() {
            return Err(capacity_error(rule));
        }
        Ok(())
    }

    pub(crate) fn submit(
        &mut self,
        world: &WorldRead<'_>,
        bindings: &Bindings,
        permit: &StructuralPermit,
        candidate: &mut Candidate,
        edits: &mut EditWriter<'_, Candidate>,
    ) {
        candidate.staged_spawns = self.staged_spawns;
        #[cfg(feature = "dev")]
        let mut dev_pool =
            (!self.despawns.is_empty()).then(|| self.pool.lock().expect("structural edit pool"));
        for entity in &self.despawns {
            if let Some(handle) = world.handle(entity.stable()) {
                if candidate.state.presentation {
                    // One that `apply_family` found on a parent is there already, and counts.
                    let place = component::<Transform3d>(world, bindings, handle);
                    candidate.departed.extend(place.map(|at| (*entity, at)));
                }
                candidate.retired_entities.push(*entity);
                #[cfg(feature = "dev")]
                if let Some(pool) = dev_pool.as_mut() {
                    pool.makers.retired(*entity);
                }
                candidate.staged_world_edits = true;
                edits.push(Edit::despawn(permit, handle));
            }
        }
        #[cfg(feature = "dev")]
        drop(dev_pool);
        for (entity, value) in self.spawns.drain(..) {
            #[cfg(feature = "multiplayer")]
            let value = {
                let mut value = value;
                if let Some(newborns) = &mut candidate.newborns {
                    newborns.push(entity, value.kind());
                }
                value
            };
            candidate.spawned_entities.push(entity);
            candidate.changed_entities.push(entity);
            spawn_edit(permit, edits, candidate, entity.stable(), value);
        }
        let mut retired_pool = None;
        for (entity, change) in self.sets.drain(..) {
            if self.retirement.retired.contains(&entity) {
                retired_pool
                    .get_or_insert_with(|| self.pool.lock().expect("structural edit pool"))
                    .components
                    .push(change);
                continue;
            }
            if let Some(handle) = world.handle(entity.stable()) {
                let index = candidate.changes.len();
                let edit = change.edit(world, handle, bindings);
                if let Some(edit) = edit {
                    candidate.changed_entities.push(entity);
                    candidate.changes.push(change);
                    candidate.staged_world_edits = true;
                    edits.push(
                        edit.stage(index, |candidate: &Candidate, i| candidate.changes[i].any()),
                    );
                    continue;
                }
            }
            self.pool
                .lock()
                .expect("structural edit pool")
                .components
                .push(change);
        }
    }
}

// SAFETY: This adapter only lends its own scratch and acquires no column loans.
#[expect(unsafe_code, reason = "trusted SDK parameter adapter")]
unsafe impl Param for Entities<'_> {
    type State = Changes;
    type Item<'t> = Entities<'t>;
    fn describe(name: &str, list: &mut ParameterList) {
        list.writer::<crate::rule::access::EntityWrites>(name);
    }
    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        state.prefabs.clone_from(&context.candidate.prefabs);
        state.staging.clone_from(&context.candidate.staging);
        state.next_entity = context.candidate.state.next_entity;
        state.reset();
        state.pool = Arc::clone(&context.candidate.edit_pool);
        if context.candidate.restored.is_some() && !state.prefabs.is_empty() {
            let world = context.world.expect("preparing structural edits");
            for &(entity, handle) in context.entities.iter() {
                if let Some(origin) =
                    component::<crate::prefab::Origin>(world, context.bindings, handle)
                    && !origin.child
                    && origin.prefab != 0
                    && !context
                        .candidate
                        .state
                        .players
                        .roster
                        .iter()
                        .any(|entry| entry.character == Some(entity))
                {
                    state.kept_roots.push((entity, origin.prefab));
                }
            }
        }

        state.world_capacity = context
            .world
            .expect("preparing structural edits")
            .capacity();
        Ok(())
    }
    fn item<'t>(state: &'t mut Self::State, context: &'t ReadContext<'_>) -> Entities<'t> {
        state.family.bind(context);
        state.prepare_prefab_buffers();
        let order = (context.candidate.restored.is_some() && !state.prefabs.is_empty())
            .then_some(&context.candidate.level_order);
        Entities(state, family::FamilyTransforms::bind(context), order)
    }
    fn journal(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        state.family.release_tree();
        // Return the structural scratch even if a query journal or the rule
        // itself refuses. The barrier will only apply it on a successful rule.
        std::mem::swap(context.changes, state);
        Ok(())
    }

    fn write(_: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        let state = &mut *context.changes;
        if let Some(error) = state.error.take() {
            return Err(error);
        }
        let world = context.world.as_ref().expect("authoritative rule").read();
        state.apply_family(context.candidate, &world, context.bindings)?;
        context
            .candidate
            .replaced_glyphs
            .append(&mut state.kept_glyphs);
        state.check(
            &world,
            context.bindings,
            context.columns,
            context.name,
            &context.candidate.state,
            &mut context.candidate.shapes,
        )?;
        state.family_edits.clear();
        context.candidate.state.next_entity = state.next_entity;
        Ok(())
    }
}

impl Changes {
    fn apply_family(
        &mut self,
        candidate: &mut Candidate,
        world: &WorldRead<'_>,
        bindings: &Bindings,
    ) -> Result {
        if self.family_edits.is_empty() {
            self.cancel_births();
            return Ok(());
        }
        let tree = &mut candidate.state.hierarchy.tree;
        for index in 0..self.family_edits.len() {
            let edit = self.family_edits[index];
            match edit {
                FamilyEdit::SetTransform(entity, change) => match change {
                    TransformChange::Two(value) => self.set(entity, ComponentChange(value)),
                    TransformChange::Three(value) => self.set(entity, ComponentChange(value)),
                },
                FamilyEdit::Move(child, parent, how, part) => {
                    candidate.derived.hierarchy_rows.invalidate();
                    let tree = Arc::make_mut(tree);
                    for entity in [Some(child), parent].into_iter().flatten() {
                        if !self.knows(entity) || self.retirement.applied.contains(&entity) {
                            return Err(Error::refused(
                                "T0313",
                                format!("entity {entity}"),
                                "attachment needs a live or reserved entity",
                                "Use a handle that has not been despawned.",
                            ));
                        }
                    }
                    match how {
                        Reparent::World => {
                            self.preserve_in::<Transform2d>(
                                tree,
                                child,
                                parent,
                                Pose::Two,
                                world,
                                bindings,
                            )?;
                            self.preserve_in::<Transform3d>(
                                tree,
                                child,
                                parent,
                                Pose::Three,
                                world,
                                bindings,
                            )?;
                        }
                        Reparent::At(pose) => self.place(child, pose),
                        Reparent::Local => {}
                    }
                    if let Some(parent) = parent {
                        tree.attach(child, parent, part)?;
                    } else {
                        tree.detach(child);
                    }
                    mark_changed_family(tree, child, &mut candidate.changed_entities);
                }
                FamilyEdit::Disable(entity, disabled) => {
                    if !self.retirement.applied.contains(&entity) {
                        candidate.derived.hierarchy_rows.invalidate();
                        let tree = Arc::make_mut(tree);
                        tree.disable(entity, disabled);
                        mark_changed_family(tree, entity, &mut candidate.changed_entities);
                    }
                }
                FamilyEdit::Retire(entity) => {
                    let start = self.family_retired.len();
                    mark_family(tree, entity, &mut self.family_retired);
                    self.retirement
                        .applied
                        .extend(&self.family_retired[start..]);
                    if !tree.empty() {
                        candidate.derived.hierarchy_rows.invalidate();
                        if candidate.state.presentation {
                            // A part stood on what carried it, which is known only until here.
                            for &retired in &self.family_retired[start..] {
                                candidate
                                    .departed
                                    .extend(self.last_place(tree, retired, world, bindings));
                            }
                        }
                        let tree = Arc::make_mut(tree);
                        tree.retire_family(&self.family_retired[start..]);
                    }
                }
            }
        }

        // The shape barrier still needs pure reparentings with no local
        // transform write. Keep the edits until check has recorded them.
        self.despawns.append(&mut self.family_retired);
        self.despawns.sort_unstable();
        self.despawns.dedup();
        self.cancel_births();
        Ok(())
    }

    pub(super) fn cancel_births(&mut self) {
        if self.despawns.is_empty() {
            return;
        }
        let mut pool = self.pool.lock().expect("structural edit pool");
        let retired = &self.retirement.retired;
        for (_, birth) in self.spawns.extract_if(.., |(id, _)| retired.contains(id)) {
            birth.recycle(&mut pool);
        }
    }

    /// An entity's own transform with what this rule has asked for it.
    fn own<T: Transform>(
        &self,
        entity: Entity,
        world: &WorldRead<'_>,
        bindings: &Bindings,
    ) -> Option<T> {
        if let Some(index) = self.birth_index(entity) {
            return self.spawns[index].1.get::<T>(&self.staging);
        }
        if let Some(&index) = self.set_index.get(&(entity, TypeId::of::<T>())) {
            return self.sets[index]
                .1
                .value()
                .and_then(|value| value.downcast_ref::<Stored<T>>())
                .map(|value| value.0);
        }
        let handle = world.handle(entity.stable())?;
        component(world, bindings, handle)
    }

    /// Where an entity that is about to go stands in the world, if it stands in 3D.
    fn last_place(
        &self,
        tree: &crate::entity::family::Tree,
        entity: Entity,
        world: &WorldRead<'_>,
        bindings: &Bindings,
    ) -> Option<(Entity, Transform3d)> {
        let local = |entity| self.own::<Transform3d>(entity, world, bindings);
        local(entity)?;
        Some((entity, tree.world(entity, local)))
    }

    fn preserve_in<T: Transform>(
        &mut self,
        tree: &crate::entity::family::Tree,
        child: Entity,
        parent: Option<Entity>,
        pose: impl FnOnce(T) -> Pose,
        world: &WorldRead<'_>,
        bindings: &Bindings,
    ) -> Result {
        let local = |entity| self.own::<T>(entity, world, bindings);
        let has_transform = |start| {
            std::iter::successors(start, |&entity| tree.parent(entity))
                .any(|entity| local(entity).is_some())
        };
        let store_transform = has_transform(Some(child)) || has_transform(parent);
        let before = tree.world(child, local);
        let parent_pose = parent.map(|entity| tree.world(entity, local));
        let local = preserve(
            parent_pose,
            before,
            child,
            parent.or_else(|| tree.parent(child)),
        )?;
        if store_transform {
            self.place(child, pose(local));
        }
        Ok(())
    }

    fn place(&mut self, entity: Entity, pose: Pose) {
        if let Some(index) = self.birth_index(entity) {
            let birth = &mut self.spawns[index].1;
            match pose {
                Pose::Two(value) => birth.two = Some(value),
                Pose::Three(value) => birth.three = Some(value),
            }
        } else {
            match pose {
                Pose::Two(value) => self.set(entity, ComponentChange(Some(Stored(value)))),
                Pose::Three(value) => self.set(entity, ComponentChange(Some(Stored(value)))),
            }
        }
    }
}

fn mark_family(tree: &crate::entity::family::Tree, entity: Entity, output: &mut Vec<Entity>) {
    let mut index = output.len();
    output.push(entity);
    while index < output.len() {
        let parent = output[index];
        output.extend_from_slice(tree.children(parent));
        index += 1;
    }
}

fn mark_changed_family(
    tree: &mut crate::entity::family::Tree,
    entity: Entity,
    output: &mut Vec<Entity>,
) {
    let start = output.len();
    mark_family(tree, entity, output);
    tree.refresh_visibility(&output[start..]);
}
