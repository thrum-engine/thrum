//! A successful restore retires the prior kept roots at the same structural barrier.
use crate::{
    Result,
    definition::respawn::Respawn,
    prefab::{Prepared, SpawnPatches},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
impl Respawn {
    pub(super) fn run(self, changes: &mut super::Changes, level_order: Option<u64>) -> Result {
        let catalog = Arc::clone(&changes.prefabs);
        let mut names = BTreeSet::new();
        for name in self.prefabs() {
            names.insert(catalog.named(name)?.key());
        }
        let order = self.ordered()?;
        changes.retire_kept(&names, level_order);
        let mut spawned = BTreeMap::new();
        for row in order {
            let parent = row.parent.and_then(|parent| spawned.get(&parent)).copied();
            let mut prefab: Prepared = (*catalog.named(&row.name)?).clone();
            for field in &row.fields {
                SpawnPatches::set(&mut prefab, field.as_ref())?;
            }
            if parent.is_none()
                && let Some((two, three)) = row.position
            {
                if let Some(two) = two {
                    SpawnPatches::set(&mut prefab, &crate::data::Stored(two))?;
                }
                if let Some(three) = three {
                    SpawnPatches::set(&mut prefab, &crate::data::Stored(three))?;
                }
            }
            let entity = changes.spawn_kept(&Arc::new(prefab), parent, row.disabled)?;
            spawned.insert(row.key, entity);
        }
        Ok(())
    }
}
