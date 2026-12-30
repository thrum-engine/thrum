//! Names shown by a developer tool. Compiling a description and preparing an
//! edit are separate transactions. A spelling belongs only to the run that accepted it.
use super::{prefab::PrefabNames, schema_id};
use std::{collections::BTreeMap, sync::Arc};

/// The names of collision layers visible to one reader.
#[doc(hidden)]
#[derive(Clone, Default, Debug)]
pub struct LayerNames(Option<Arc<BTreeMap<u128, String>>>);

impl LayerNames {
    pub(crate) fn keep(&mut self, name: &str) {
        let key = schema_id(name, &[]);
        if self.get(key).is_none() {
            Arc::make_mut(self.0.get_or_insert_with(Arc::default)).insert(key, name.to_owned());
        }
    }

    #[cfg(not(thrum_flat))]
    pub(crate) fn include(&mut self, other: &Self) {
        for name in other.0.iter().flat_map(|names| names.values()) {
            self.keep(name);
        }
    }

    pub(crate) fn word(&self, key: u128) -> String {
        if let Some(name) = self.get(key) {
            return name.to_owned();
        }
        if key == schema_id("default", &[]) {
            return "default".to_owned();
        }
        format!("unnamed {:08x}", key >> 96)
    }

    pub(crate) fn get(&self, key: u128) -> Option<&str> {
        self.0.as_ref()?.get(&key).map(String::as_str)
    }
}

/// A decoder can resolve an existing prefab and propose layer names. It
/// cannot publish either. The caller drops these proposals on any refusal.
#[doc(hidden)]
pub struct EditNames<'a> {
    pub(crate) prefabs: &'a PrefabNames,
    pub(crate) layers: Vec<String>,
}

impl<'a> EditNames<'a> {
    pub(crate) fn new(prefabs: &'a PrefabNames) -> Self {
        Self {
            prefabs,
            layers: Vec::new(),
        }
    }
}
