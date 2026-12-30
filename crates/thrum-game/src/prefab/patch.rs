//! Resolve a spawn from its staged fields first, then its immutable template.
//! Copy the baseline out of scratch before invoking any author callback.

use super::{Field, FieldTweak, PlacementEdits, Prepared, SpawnPatch, SpawnPatches};
use crate::{Component, Result, definition::column::Column};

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

    pub(super) fn baseline<T: Component>(&self) -> Result<T> {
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

    fn set_if_missing(&mut self, field: &dyn Field) -> Result {
        let column = field.column();
        if self
            .template
            .is_some_and(|template| template.field(column).is_some())
        {
            return Ok(());
        }
        let mut staging = self.staging.lock().expect("prefab spawn staging");
        let values = staging.writable(column)?;
        if values.get(self.entity).is_none() {
            values.append(self.entity, field.read());
            self.changed = true;
        }
        Ok(())
    }

    fn tweak(&mut self, tweak: &dyn FieldTweak) -> Result {
        tweak.stage(self)
    }
}
