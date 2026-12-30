//! Typed column registration, binding and prepared values. A column can
//! describe a write before the runtime supplies its candidate payload.
use crate::Entity;
use std::{
    any::{Any, TypeId},
    collections::HashMap,
};
use thrum_core::{
    Handle,
    sim::{ComponentWrite, EntityWriter, RegisteredWorldError, WorldRead},
};

use thrum_core::sim::{
    AccessMode, ComponentKey, ComponentRegistry, ComponentSchemaId, ReadPermit, RuleColumn,
    RuleRows, RuleStorage, SystemPermits, WorldTxn, WritePermit,
};

use crate::{Component, Data, Error, Result, data::Stored, names::type_name};

type ErasedPermit = Box<dyn Any + Send + Sync>;

#[cfg(feature = "dev")]
type InspectColumn = fn(
    &Bindings,
    &WorldRead<'_>,
    Handle,
    &[String],
    &crate::ids::layer::LayerNames,
) -> Option<Result<crate::ids::FieldValue>>;
#[cfg(feature = "dev")]
type PrepareComponentEdit = fn(
    &mut crate::ids::layer::EditNames<'_>,
    &Bindings,
    &WorldRead<'_>,
    Handle,
    &[String],
    &crate::ids::FieldValue,
) -> Result<std::sync::Arc<dyn PreparedComponent>>;

#[derive(Clone, Copy)]
#[doc(hidden)]
/// A registered component storage column.
///
/// ```
/// let _column: Option<thrum::__derive::Column> = None;
/// ```
pub struct Column {
    pub(crate) key: ComponentKey,
    pub(crate) type_id: TypeId,
    pub(crate) name: &'static str,
    pub(crate) keep: fn(&Bindings, &WorldRead<'_>, Handle) -> Option<crate::data::value::ValueRef>,
    pub(crate) stage: fn(usize) -> Box<dyn StagedColumn>,
    spatial: fn() -> bool,
    pub(crate) schema_name: &'static str,
    schema: fn(crate::ids::Epoch) -> ComponentSchemaId,
    #[cfg(feature = "dev")]
    pub(crate) inspect: InspectColumn,
    #[cfg(feature = "dev")]
    pub(crate) shape: fn() -> crate::ids::FieldValue,
    #[cfg(feature = "dev")]
    pub(crate) edit: PrepareComponentEdit,
    register: fn(&mut ComponentRegistry, ComponentSchemaId) -> Result,
    pub(crate) publish: fn(&mut ComponentRegistry, bool) -> Result,
    bind: fn(SystemPermits<'_>, AccessMode) -> Binding,
}

impl Column {
    pub(crate) fn needs_spatial_set(&self) -> bool {
        (self.spatial)()
    }

    pub(crate) fn schema_id(self, epoch: crate::ids::Epoch) -> u128 {
        (self.schema)(epoch).0
    }

    pub(crate) fn of<T: Data>() -> Self {
        Self {
            key: ComponentKey::of::<Stored<T>>(),
            type_id: TypeId::of::<T>(),
            name: crate::names::registered::<T>(),
            keep: |bindings, world, handle| {
                world
                    .with(bindings.read::<T>(), handle, |stored| {
                        let result: crate::data::value::ValueRef =
                            std::sync::Arc::new(stored.0.clone());
                        result
                    })
                    .ok()
            },
            stage: Values::<T>::allocate,
            #[cfg(feature = "dev")]
            inspect: |bindings, world, handle, field, layers| {
                world
                    .with(bindings.read::<T>(), handle, |stored| {
                        if field.is_empty() {
                            Ok(stored.0.dev_read_in(layers))
                        } else {
                            stored.0.dev_field(field, layers)
                        }
                    })
                    .ok()
            },
            #[cfg(feature = "dev")]
            shape: T::dev_shape,
            #[cfg(feature = "dev")]
            edit: |names, bindings, world, handle, field, value| {
                let mut next = world
                    .with(bindings.read::<T>(), handle, |stored| stored.0.clone())
                    .map_err(|error| Error::invalid(type_name::<T>(), error.to_string()))?;
                next.dev_edit(field, value, names)?;
                crate::data::value::check_value(&next)?;
                Ok(std::sync::Arc::new(next))
            },
            spatial: crate::data::needs_spatial_set::<T>,
            schema_name: T::SCHEMA,
            schema: |epoch| {
                ComponentSchemaId(match epoch {
                    crate::ids::Epoch::Canonical => T::SCHEMA_ID,
                    crate::ids::Epoch::Original => {
                        crate::data::schema_hash(T::FORMER_SCHEMA_ID, type_name::<T>().as_bytes())
                    }
                })
            },
            register: |registry, schema| {
                registry
                    .register_cloned_profile::<Stored<T>>(schema, |_| 0)
                    .map(|key| {
                        // A world that holds none of an engine component keeps its digest
                        // when the engine gains that component or changes it.
                        if crate::names::engine(crate::names::registered::<T>()) {
                            registry.leave_out_while_unused(key);
                        }
                    })
                    .map_err(|error| {
                        Error::refused(
                            "T0200",
                            type_name::<T>(),
                            error.to_string(),
                            "Give each world type a distinct name and schema.",
                        )
                    })
            },
            publish: |registry, temporal| {
                registry
                    .select_publication::<Stored<T>>(temporal)
                    .map_err(|error| Error::invalid(type_name::<T>(), error.to_string()))
            },
            bind: bind::<T>,
        }
    }

    pub(crate) fn register(
        self,
        registry: &mut ComponentRegistry,
        epoch: crate::ids::Epoch,
    ) -> Result {
        if registry.schema(self.key).is_none() {
            (self.register)(registry, (self.schema)(epoch))?;
        }
        Ok(())
    }

    #[cfg(any(test, feature = "multiplayer"))]
    pub(crate) fn stable_schema(self) -> ComponentSchemaId {
        (self.schema)(crate::ids::Epoch::Canonical)
    }
}

pub(crate) struct Binding {
    read: ErasedPermit,
    write: Option<ErasedPermit>,
    loan: fn(&mut WorldTxn<'_>, &ErasedPermit) -> RuleStorage,
}

fn bind<T: Data>(runtime: SystemPermits<'_>, mode: AccessMode) -> Binding {
    Binding {
        loan: |world, permit| {
            world
                .rule_storage(
                    permit
                        .downcast_ref::<ReadPermit<Stored<T>>>()
                        .expect("typed loan binding"),
                )
                .expect("declared component loan")
        },
        read: Box::new(runtime.read_permit::<Stored<T>>().expect("declared read")),
        write: (mode == AccessMode::Write).then(|| -> ErasedPermit {
            Box::new(runtime.write_permit::<Stored<T>>().expect("declared write"))
        }),
    }
}

#[derive(Default)]
pub(crate) struct Bindings(HashMap<TypeId, Binding>);

impl Bindings {
    pub(crate) fn new(runtime: SystemPermits<'_>, columns: &[(Column, AccessMode)]) -> Self {
        Self(
            columns
                .iter()
                .map(|&(column, mode)| (column.type_id, (column.bind)(runtime, mode)))
                .collect(),
        )
    }

    pub(crate) fn prepare_loans(
        &self,
        world: &mut WorldTxn<'_>,
        columns: &[TypeId],
        loans: &mut Loans,
    ) {
        loans.columns.extend(columns.iter().map(|id| {
            let binding = &self.0[id];
            (*id, (binding.loan)(world, &binding.read))
        }));
        loans.rows = loans.family.then(|| world.rule_rows());
    }

    pub(crate) fn try_read<T: Data>(&self) -> Option<&ReadPermit<Stored<T>>> {
        self.0
            .get(&TypeId::of::<T>())
            .and_then(|binding| binding.read.downcast_ref())
    }

    pub(crate) fn read<T: Data>(&self) -> &ReadPermit<Stored<T>> {
        self.try_read::<T>().expect("typed read binding")
    }

    pub(crate) fn write<T: Data>(&self) -> &WritePermit<Stored<T>> {
        self.0[&TypeId::of::<T>()]
            .write
            .as_ref()
            .expect("declared mutable binding")
            .downcast_ref()
            .expect("typed write binding")
    }
}

#[derive(Default)]
pub(crate) struct Loans {
    columns: HashMap<TypeId, RuleStorage>,
    family: bool,
    pub(crate) rows: Option<RuleRows>,
}

impl Loans {
    pub(crate) fn new(family: bool) -> Self {
        Self {
            family,
            ..Self::default()
        }
    }

    pub(crate) fn clear(&mut self) {
        self.columns.clear();
        self.rows = None;
    }

    pub(crate) fn column<T: Component>(&self) -> RuleColumn<Stored<T>> {
        self.columns[&TypeId::of::<T>()].typed()
    }
}

pub(crate) trait StagedColumn: Send + Sync {
    fn column(&self) -> Column;
    fn append(&mut self, entity: Entity, value: &dyn Any);
    fn get(&self, entity: Entity) -> Option<&dyn Any>;
    fn fill(
        &self,
        entity: Entity,
        writer: &mut EntityWriter<'_>,
    ) -> std::result::Result<(), RegisteredWorldError>;
    fn clear(&mut self);
    fn reserve(&mut self, capacity: usize);
}

struct Values<T>(Vec<(Entity, T)>);

impl<T: Data> Values<T> {
    fn allocate(capacity: usize) -> Box<dyn StagedColumn> {
        Box::new(Self(Vec::with_capacity(capacity)))
    }

    fn index(&self, entity: Entity) -> Option<usize> {
        self.0.binary_search_by_key(&entity, |row| row.0).ok()
    }
}

impl<T: Data> StagedColumn for Values<T> {
    fn column(&self) -> Column {
        Column::of::<T>()
    }

    fn append(&mut self, entity: Entity, value: &dyn Any) {
        let value = value
            .downcast_ref::<T>()
            .expect("staging column type")
            .clone();
        if let Some(last) = self.0.last_mut()
            && last.0 == entity
        {
            last.1 = value;
        } else {
            self.0.push((entity, value));
        }
    }

    fn get(&self, entity: Entity) -> Option<&dyn Any> {
        self.index(entity)
            .map(|index| -> &dyn Any { &self.0[index].1 })
    }

    fn fill(
        &self,
        entity: Entity,
        writer: &mut EntityWriter<'_>,
    ) -> std::result::Result<(), RegisteredWorldError> {
        if let Some(index) = self.index(entity) {
            writer.add(Stored(self.0[index].1.clone()))?;
        }
        Ok(())
    }

    fn clear(&mut self) {
        self.0.clear();
    }

    fn reserve(&mut self, capacity: usize) {
        self.0.reserve(capacity.saturating_sub(self.0.len()));
    }
}

/// Bundle validation already reported any unregistered SDK component.
pub(crate) fn add<T: Data>(writer: &mut EntityWriter<'_>, value: T) -> Written {
    match writer.add(Stored(value)) {
        Ok(_) | Err(RegisteredWorldError::UnregisteredComponent) => Ok(()),
        Err(error) => Err(error),
    }
}

pub(crate) trait QueuedComponent: Send + Sync {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn column(&self) -> Column;
    fn any(&self) -> &dyn Any;
    fn value(&self) -> Option<&dyn Any>;
    fn edit(
        &self,
        world: &WorldRead<'_>,
        handle: Handle,
        bindings: &Bindings,
    ) -> Option<ComponentWrite>;
    /// Give an entity that is being born the new value, if there is one.
    fn fill(&self, writer: &mut EntityWriter<'_>) -> Written;
}

type Written = core::result::Result<(), RegisteredWorldError>;

pub(crate) struct ComponentChange<T: Data>(pub(crate) Option<Stored<T>>);

impl<T: Data> QueuedComponent for ComponentChange<T> {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn column(&self) -> Column {
        Column::of::<T>()
    }
    fn value(&self) -> Option<&dyn Any> {
        self.0.as_ref().map(|value| -> &dyn Any { value })
    }

    fn any(&self) -> &dyn Any {
        self.0
            .as_ref()
            .expect("only insert and replace use the value")
    }
    fn edit(
        &self,
        world: &WorldRead<'_>,
        handle: Handle,
        bindings: &Bindings,
    ) -> Option<ComponentWrite> {
        let permit = bindings.write::<T>();
        let present = world.has_component(handle, self.column().key);
        match (&self.0, present) {
            (Some(next), true) => {
                let unchanged = world
                    .with(bindings.read::<T>(), handle, |current| current == next)
                    .expect("registered component on a live entity");
                (!unchanged).then(|| ComponentWrite::replace(permit, handle))
            }
            (Some(_), false) => Some(ComponentWrite::insert(permit, handle)),
            (None, true) => Some(ComponentWrite::remove(permit, handle)),
            (None, false) => None,
        }
    }
    fn fill(&self, writer: &mut EntityWriter<'_>) -> Written {
        if let Some(Stored(value)) = &self.0 {
            add(writer, value.clone())?;
        }
        Ok(())
    }
}

impl<T: Data> ComponentChange<T> {
    pub(crate) fn pooled(
        self,
        spares: &mut Vec<Box<dyn QueuedComponent>>,
    ) -> Box<dyn QueuedComponent> {
        let value = self;
        if let Some(index) = spares
            .iter_mut()
            .position(|edit| edit.as_any_mut().is::<ComponentChange<T>>())
        {
            let mut edit = spares.swap_remove(index);
            *edit
                .as_any_mut()
                .downcast_mut::<ComponentChange<T>>()
                .expect("same component type") = value;
            edit
        } else {
            Box::new(value)
        }
    }
}

/// One validated tool edit. It can supply a typed column value but has
/// no authority to alter a scene, the edit queue or another component.
#[cfg(feature = "dev")]
pub(crate) trait PreparedComponent: crate::data::value::Value {
    fn prepare(&self, spares: &mut Vec<Box<dyn QueuedComponent>>) -> Box<dyn QueuedComponent>;
}
#[cfg(feature = "dev")]
impl<T: Data> PreparedComponent for T {
    fn prepare(&self, spares: &mut Vec<Box<dyn QueuedComponent>>) -> Box<dyn QueuedComponent> {
        ComponentChange(Some(Stored(self.clone()))).pooled(spares)
    }
}

pub(crate) fn component<T: Data>(
    world: &WorldRead<'_>,
    bindings: &Bindings,
    handle: Handle,
) -> Option<T> {
    let permit = bindings.try_read::<T>()?;
    world.with(permit, handle, |stored| stored.0.clone()).ok()
}

/// Refuse a component that nothing in the game reads. One of the SDK's own is read by a camera or a
/// step, so registering it would only hide that nothing comes of it.
pub(crate) fn unregistered(rule: &str, component: &'static str) -> Error {
    let short = crate::names::short(component);
    let (problem, remedy) = match crate::names::engine(component).then_some(short) {
        Some("Model" | "Light3d") => (
            format!("no scene of the game shows a {short}"),
            "Make the scene 3D with scene.camera(Camera3d::looking_at(..)) or another Camera3d.",
        ),
        Some("Sprite" | "Shape2d" | "Light2d") => (
            format!("no scene of the game shows a {short}"),
            "Give the scene a camera with scene.camera(Camera2d::fit_height(..)).",
        ),
        Some("Body2d") => (
            "no scene of the game moves a Body2d".to_owned(),
            "Add physics::step to scene.rules(..), after the rules that push.",
        ),
        Some("Body3d") => (
            "no scene of the game moves a Body3d".to_owned(),
            "Add physics3d::step to scene.rules(..), after the rules that push.",
        ),
        Some("Walker3d" | "Senses3d") => (
            format!("no scene of the game has the walkers' step, which is what uses a {short}"),
            "Add walkers3d::step to scene.rules(..), after the rules that give orders.",
        ),
        Some("Collider2d") => (
            "no rule of the game reads a Collider2d".to_owned(),
            "Take Space2d in the rule that asks what it touches, or add physics::step to scene.rules(..).",
        ),
        Some("Collider3d") => (
            "no rule of the game reads a Collider3d".to_owned(),
            "Take Space3d in the rule that asks what it touches, or add physics3d::step to scene.rules(..).",
        ),
        _ => (
            format!(
                "component {component} is not registered, as no rule or frame function reads it"
            ),
            "Read it in a rule or a frame function, or register it with Game::component::<T>().",
        ),
    };
    Error::refused("T0301", rule, problem, remedy)
}

#[cfg(feature = "multiplayer")]
pub(crate) mod controller;
