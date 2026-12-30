//! A committed entity and the permissions, names and component readers of its own run.
//! Only a stable identity survives a watch. Resolve its handle again on every tick.
use crate::{
    Entity, Error, Result,
    dev::{self, EntityWatch, Group},
    ids::layer::LayerNames,
    prefab::{Catalog, Origin},
    rule::access::{Bindings, Column},
    run::WorldRun,
    runtime::collect_entities,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use thrum_core::{Handle, sim::WorldRead};

pub(in crate::game) struct EntityInspection<'a> {
    world: WorldRead<'a>,
    bindings: &'a Bindings,
    columns: &'a [Column],
    prefabs: &'a Catalog,
    layers: &'a LayerNames,
}

impl<'run> EntityInspection<'run> {
    pub(super) fn new(run: &'run WorldRun) -> Self {
        let authority = run.authority();
        Self {
            world: run.read(),
            bindings: authority.bindings(),
            columns: &authority.program.columns,
            prefabs: &authority.program.prefabs,
            layers: &authority.layers,
        }
    }

    pub(super) fn column(&self, name: &str) -> Result<Column> {
        let columns = self.columns;
        let mut found = columns
            .iter()
            .copied()
            .filter(|column| dev::names_match(column.name, name));
        let column = found.next().ok_or_else(|| {
            let known = columns.iter().map(|column| column.name);
            crate::error::unknown_name("component", name, known)
        })?;
        if found.next().is_some() {
            return Err(Error::invalid(
                name,
                "ambiguous component, use its full name",
            ));
        }
        Ok(column)
    }

    fn columns_for<'a>(&self, names: &'a [String]) -> Result<Vec<(&'a str, Column)>> {
        names
            .iter()
            .map(|name| Ok((name.as_str(), self.column(name)?)))
            .collect()
    }

    fn selected<'a>(&self, names: &'a [String]) -> Result<Vec<(&'a str, Column)>> {
        if names.is_empty() {
            Ok(self
                .columns
                .iter()
                .map(|&column| (column.name, column))
                .collect())
        } else {
            self.columns_for(names)
        }
    }

    pub(super) fn find(&self, id: &str) -> Result<(Entity, Handle)> {
        let entity = u128::from_str_radix(id, 16)
            .map(Entity)
            .map_err(|_| Error::invalid(id, "expected a hexadecimal entity identity"))?;
        let handle = self
            .world
            .handle(entity.stable())
            .ok_or_else(|| Error::invalid(id, "entity is no longer alive"))?;
        Ok((entity, handle))
    }

    pub(super) fn matching(
        &self,
        group: Group,
        has: Option<&str>,
        components: &[String],
        limit: usize,
    ) -> Result<Value> {
        enum Selection {
            Prefab(u128),
            Unassigned,
            Component(thrum_core::sim::ComponentKey),
        }

        let columns = self.columns_for(components)?;
        let selection = match group {
            Group::Prefab { name } => Selection::Prefab(self.prefabs.named(&name)?.dev_key()),
            Group::Unassigned => Selection::Unassigned,
            Group::Component { name } => Selection::Component(self.column(&name)?.key),
        };
        let has = has
            .map(|name| self.column(name).map(|column| column.key))
            .transpose()?;
        let mut ordered = Vec::new();
        if limit != 0 {
            collect_entities(&self.world, &mut ordered);
        }
        let rows = ordered
            .into_iter()
            .filter(|&(_, handle)| match selection {
                Selection::Prefab(key) => self.origin(handle) == Some(key),
                Selection::Unassigned => self.origin(handle).is_none(),
                Selection::Component(key) => self.world.has_component(handle, key),
            })
            .filter(|&(_, handle)| has.is_none_or(|key| self.world.has_component(handle, key)))
            .take(limit)
            .map(|(id, handle)| {
                let mut row = self.row(handle, id, &columns);
                row["has"] = self.components(handle);
                row
            })
            .collect();
        Ok(Value::Array(rows))
    }

    /// The components an entity has, each by the shortest name a request accepts.
    fn components(&self, handle: Handle) -> Value {
        let columns = self.columns;
        columns
            .iter()
            .filter(|column| self.world.has_component(handle, column.key))
            .map(|column| {
                let short = dev::short_type(column.name);
                if columns
                    .iter()
                    .any(|other| other.key != column.key && dev::names_match(other.name, &short))
                {
                    crate::names::presented(column.name).into_owned()
                } else {
                    short
                }
            })
            .collect()
    }

    fn read(
        &self,
        handle: Handle,
        entity: Entity,
        components: &[String],
        field: &[String],
    ) -> Result<Value> {
        if field.is_empty() {
            return Ok(self.row(handle, entity, &self.selected(components)?));
        }
        // A field path applies to one requested component, just as a
        // resource field path applies to one named resource.
        let [name] = components else {
            return Err(Error::invalid(
                "dev entity",
                "select exactly one component with a field path",
            ));
        };
        let column = self.column(name)?;
        (column.inspect)(self.bindings, &self.world, handle, field, self.layers)
            .ok_or_else(|| Error::invalid(name, "entity does not have that component"))?
    }

    fn row(&self, handle: Handle, id: Entity, selected: &[(&str, Column)]) -> Value {
        let fields: BTreeMap<_, _> = selected
            .iter()
            .filter_map(|(name, column)| {
                (column.inspect)(self.bindings, &self.world, handle, &[], self.layers).map(
                    |fields| {
                        (
                            crate::names::presented(name),
                            fields.expect("an empty path reads the whole component"),
                        )
                    },
                )
            })
            .collect();
        json!({"entity": format!("{:032x}", id.0), "components": fields})
    }

    pub(super) fn prefab_counts(
        &self,
        profile: Option<&dev::Profile>,
    ) -> (BTreeMap<&'static str, usize>, usize) {
        let mut counts: HashMap<_, _> = self
            .prefabs
            .keys_and_names()
            .map(|(key, name)| {
                if let Some(profile) = profile {
                    profile.count_prefab();
                }
                (key, (name, 0_usize))
            })
            .collect();

        let mut unassigned = 0;
        for (_, handle) in lives(&self.world) {
            if let Some(key) = self.origin(handle)
                && let Some((_, count)) = counts.get_mut(&key)
            {
                *count += 1;
            } else {
                unassigned += 1;
            }
        }
        (counts.into_values().collect(), unassigned)
    }

    pub(in crate::game) fn origin(&self, handle: Handle) -> Option<u128> {
        if self.prefabs.is_empty() {
            return None;
        }
        self.world
            .with(self.bindings.read::<Origin>(), handle, |stored| {
                stored.0.prefab
            })
            .ok()
    }

    /// One entity's values, and what else it has when no field was named.
    pub(super) fn named(
        &self,
        entity: &str,
        components: &[String],
        field: &[String],
    ) -> Result<Value> {
        let (entity, handle) = self.find(entity)?;

        let mut read = self.read(handle, entity, components, field)?;
        if field.is_empty() {
            read["has"] = self.components(handle);
        }
        Ok(read)
    }

    /// Resolve a live watch once, then retain only the stable identity.
    pub(super) fn watch(
        &self,
        entity: &str,
        components: Vec<String>,
        field: Vec<String>,
    ) -> Result<EntityWatch> {
        let (entity, handle) = self.find(entity)?;
        if field.is_empty() {
            self.selected(&components)?;
        } else {
            self.read(handle, entity, &components, &field)?;
        }
        Ok(EntityWatch {
            entity,
            components,
            field,
        })
    }

    pub(super) fn watched(&self, watch: &EntityWatch) -> Result<Value> {
        self.world
            .handle(watch.entity.stable())
            .map_or(Ok(Value::Null), |handle| {
                self.read(handle, watch.entity, &watch.components, &watch.field)
            })
    }

    pub(super) fn snapshot(&self, limit: usize) -> Result<(BTreeMap<String, Value>, usize)> {
        let mut live = Vec::new();
        collect_entities(&self.world, &mut live);
        let columns = self.selected(&[])?;
        let prefabs: BTreeMap<_, _> = self.prefabs.keys_and_names().collect();
        let entities: BTreeMap<_, _> = live
            .iter()
            .take(limit)
            .map(|&(id, handle)| {
                let mut row = self.row(handle, id, &columns);
                let made = self.origin(handle);
                let made = made.and_then(|key| prefabs.get(&key));
                (
                    format!("{:032x}", id.0),
                    json!({"prefab": made, "components": row["components"].take()}),
                )
            })
            .collect();
        Ok((entities, live.len().saturating_sub(limit)))
    }

    pub(in crate::game) fn prefab_name(&self, handle: Handle) -> Option<&'static str> {
        let id = self.origin(handle)?;
        self.prefabs
            .keys_and_names()
            .find_map(|(key, name)| (key == id).then_some(name))
    }
}

/// Scan the committed live slots. Sort only where the response promises an order.
pub(super) fn lives<'a>(world: &'a WorldRead<'_>) -> impl Iterator<Item = (Entity, Handle)> + 'a {
    (0..world.capacity()).filter_map(|slot| {
        let slot = world.live_at_slot(u32::try_from(slot).expect("checked capacity"))?;
        Some((Entity(slot.stable_id().0), slot.handle()))
    })
}
