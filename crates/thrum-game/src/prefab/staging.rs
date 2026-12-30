//! Scratch columns written while a batch of births is pending. The caller
//! owns the entity and its defaults, this storage only knows registered columns.
use crate::{
    Entity, Result,
    definition::column::{Column, StagedColumn, unregistered},
};
use std::{any::Any, collections::HashMap};
use thrum_core::sim::{EntityWriter, RegisteredWorldError};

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

    pub(super) fn writable(&mut self, column: Column) -> Result<&mut dyn StagedColumn> {
        let index = self
            .index(column)
            .ok_or_else(|| unregistered(column.name, column.name))?;
        if !self.used[index] {
            self.touched.push(index);
            self.used[index] = true;
        }
        Ok(self.columns[index].as_mut())
    }
}
