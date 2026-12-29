use std::{any::Any, collections::HashMap, sync::Mutex};

use thrum_core::sim::{EntityWriter, RegisteredWorldError};

use crate::{Component, Entity, Result, rule::access::Column};

use super::{Field, FieldTweak, PlacementEdits, Prepared, SpawnPatches};

use crate::definition::column::StagedColumn;

#[derive(Default)]
pub(crate) struct Staging {
    by_type: HashMap<std::any::TypeId, usize>,
    columns: Vec<Box<dyn StagedColumn>>,
    touched: Vec<usize>,
    used: Vec<bool>,
}
impl Staging {
    pub(crate) fn new(columns: &[Column], capacity: usize) -> Self {
        Self {
            by_type: columns
                .iter()
                .enumerate()
                .map(|(index, column)| (column.type_id, index))
                .collect(),
            columns: columns
                .iter()
                .map(|column| (column.stage)(capacity))
                .collect(),
            touched: Vec::with_capacity(columns.len()),
            used: vec![false; columns.len()],
        }
    }

    pub(crate) fn clear(&mut self) {
        for index in self.touched.drain(..) {
            self.columns[index].clear();
            self.used[index] = false;
        }
    }

    pub(crate) fn reserve(&mut self, capacity: usize) {
        for column in &mut self.columns {
            column.reserve(capacity);
        }
    }

    pub(crate) fn get(&self, entity: Entity, column: Column) -> Option<&dyn Any> {
        self.by_type
            .get(&column.type_id)
            .and_then(|&index| self.columns[index].get(entity))
    }

    pub(crate) fn fill(
        &self,
        entity: Entity,
        writer: &mut EntityWriter<'_>,
        omitted: impl Fn(Column) -> bool,
    ) -> std::result::Result<(), RegisteredWorldError> {
        for &index in &self.touched {
            let values = &self.columns[index];
            if !omitted(values.column()) {
                values.fill(entity, writer)?;
            }
        }
        Ok(())
    }

    fn index(&self, column: Column) -> Option<usize> {
        self.by_type.get(&column.type_id).copied()
    }

    fn writable(&mut self, column: Column) -> Result<&mut dyn StagedColumn> {
        let index = self
            .index(column)
            .ok_or_else(|| crate::rule::access::unregistered(column.name, column.name))?;
        if !self.used[index] {
            self.touched.push(index);
            self.used[index] = true;
        }
        Ok(self.columns[index].as_mut())
    }
}

pub(crate) struct SpawnPatch<'a> {
    pub(crate) staging: &'a Mutex<Staging>,
    pub(crate) entity: Entity,
    pub(crate) template: Option<&'a Prepared>,
    pub(crate) changed: bool,
}

impl SpawnPatch<'_> {
    fn current<T: Component>(&self) -> Option<T> {
        let column = Column::of::<T>();
        let staging = self.staging.lock().expect("prefab spawn staging");
        staging
            .get(self.entity, column)
            .and_then(|value| value.downcast_ref::<T>())
            .cloned()
            .or_else(|| self.template.and_then(Prepared::get))
    }

    pub(crate) fn baseline<T: Component>(&self) -> Result<T> {
        self.current().ok_or_else(|| {
            super::missing_tweak(
                self.template.map_or("spawn", Prepared::name),
                Column::of::<T>(),
            )
        })
    }
}

impl SpawnPatches for SpawnPatch<'_> {
    fn place(&mut self, placement: PlacementEdits) -> Result {
        if let Some(pose) = placement.resolve(|| self.current(), || self.current()) {
            pose.field(|field| self.set(field))?;
        }
        Ok(())
    }

    fn set(&mut self, field: &dyn Field) -> Result {
        self.staging
            .lock()
            .expect("prefab spawn staging")
            .writable(field.column())?
            .append(self.entity, field.read());
        self.changed = true;
        Ok(())
    }

    fn tweak(&mut self, tweak: &dyn FieldTweak) -> Result {
        tweak.stage(self)
    }
}
