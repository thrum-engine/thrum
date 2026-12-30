//! Tables of the compiled catalog, in declaration order. The image reader
//! and all validation passes share one index by record type and key.

use crate::{Error, Result, data::schema_id};
use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
    sync::Arc,
};

pub(super) trait Table: Any + Send + Sync {
    fn kind() -> TypeId
    where
        Self: Sized;
    fn any(&self) -> &dyn Any;
    fn any_mut(&mut self) -> &mut dyn Any;
    fn names(&self) -> Box<dyn Iterator<Item = &str> + '_>;
    fn name_of(&self, key: u128) -> Option<&str>;
    fn bind(
        &mut self,
        tiles: &mut BTreeMap<u128, crate::Tilemap>,
        tile_names: &mut BTreeMap<u128, String>,
        glyphs: &dyn Fn(char) -> bool,
    ) -> Result;
    fn validate(&self, catalog: &Catalog) -> Result;
    fn validate_game(&self, catalog: &Catalog) -> Result;
}

#[doc(hidden)]
#[derive(Default)]
///
/// ```
/// use thrum::prelude::*;
/// let _ = thrum::__derive::ContentCatalog::default();
/// ```
pub struct Catalog {
    // A stored checkpoint can outlive the session that checked it. Its
    // typed decoder keeps the same published links, never a live game.
    published: std::sync::Weak<Self>,
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    pub(crate) labels: Arc<crate::ids::model::Names>,
    #[cfg(not(thrum_flat))]
    pub(crate) scenery: Arc<crate::ids::scenery::SceneryCatalog>,
    pub(crate) prefabs: Arc<crate::ids::prefab::PrefabNames>,
    pub(super) spellings: BTreeMap<(TypeId, u128), String>,
    /// Keep diagnostic and validation order independent of the process's type IDs.
    by_type: Vec<(TypeId, usize)>,
    types: Vec<(TypeId, Box<dyn Table>)>,
    pub(crate) tiles: BTreeMap<u128, crate::Tilemap>,
    pub(crate) tile_names: BTreeMap<u128, String>,
    #[cfg(feature = "multiplayer")]
    pub(super) match_records: BTreeMap<MatchRecord, [u8; 32]>,
}

#[cfg(feature = "multiplayer")]
type MatchRecord = (std::borrow::Cow<'static, str>, u128, String);

impl crate::data::ImageSource for Catalog {
    fn retain_for_save(&self) -> Option<Arc<dyn crate::data::ImageSource>> {
        Some(self.published.upgrade()?)
    }
    fn has_record(&self, kind: TypeId, key: u128) -> bool {
        self.has_record(kind, key)
    }
    fn asset_name(&self, id: u128) -> Option<&'static str> {
        self.labels.of(id)
    }
    #[cfg(not(thrum_flat))]
    fn scenery(&self) -> &crate::ids::scenery::SceneryCatalog {
        &self.scenery
    }
    fn prefabs(&self) -> &crate::ids::prefab::PrefabNames {
        &self.prefabs
    }
}

impl Catalog {
    fn lookup(&self, kind: TypeId) -> Option<&dyn Table> {
        let index = self
            .by_type
            .binary_search_by_key(&kind, |&(id, _)| id)
            .ok()?;
        Some(self.types[self.by_type[index].1].1.as_ref())
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn match_records(&self) -> &BTreeMap<MatchRecord, [u8; 32]> {
        &self.match_records
    }

    #[cfg(thrum_play)]
    pub(crate) fn reference_name(&self, kind: TypeId, key: u128) -> Option<&str> {
        self.lookup(kind)?.name_of(key)
    }

    pub(super) fn table_mut<T: Table + Default>(&mut self) -> &mut T {
        let id = T::kind();
        let index = match self.by_type.binary_search_by_key(&id, |&(known, _)| known) {
            Ok(at) => self.by_type[at].1,
            Err(at) => {
                let index = self.types.len();
                self.types.push((id, Box::new(T::default())));
                self.by_type.insert(at, (id, index));
                index
            }
        };
        self.types[index]
            .1
            .any_mut()
            .downcast_mut()
            .expect("known content type")
    }

    pub(super) fn table<T: Table>(&self) -> Option<&T> {
        self.lookup(T::kind())?.any().downcast_ref()
    }

    pub(crate) fn record_names(&self) -> BTreeMap<u128, String> {
        let mut names = BTreeMap::new();
        for (_, table) in &self.types {
            for name in table.names() {
                names.insert(schema_id(name, &[]), name.to_owned());
            }
        }
        names
    }

    pub(crate) fn empty(
        labels: Arc<crate::ids::model::Names>,
        #[cfg(not(thrum_flat))] scenery: Arc<crate::ids::scenery::SceneryCatalog>,
    ) -> Self {
        Self {
            labels,
            #[cfg(not(thrum_flat))]
            scenery,
            ..Self::default()
        }
    }

    pub(super) fn check_id(&self, kind: TypeId, name: &str, source: &str) -> Result {
        let table = self.lookup(kind);
        if table.and_then(|records| records.name_of(schema_id(name, &[]))) == Some(name) {
            return Ok(());
        }
        let nearest = table.and_then(|records| nearest(name, records.names()));
        Err(Error::refused(
            "T0602",
            source,
            missing("record", name, nearest),
            "Use the name of an existing RON record or add that record.",
        ))
    }

    pub(crate) fn has_record(&self, kind: TypeId, key: u128) -> bool {
        self.lookup(kind)
            .and_then(|records| records.name_of(key))
            .is_some()
    }

    pub(super) fn check_key(
        &self,
        kind: TypeId,
        key: u128,
        source: impl FnOnce() -> String,
    ) -> Result {
        if self.has_record(kind, key) {
            return Ok(());
        }
        Err(Error::refused(
            "T0602",
            source(),
            unknown_key(key, self.lookup(kind)),
            "Check the RON record name or pass a matching fixture to with_content.",
        ))
    }

    pub(crate) fn check_value(
        &self,
        value: &dyn crate::data::value::Value,
        source: impl Fn() -> String,
    ) -> Result {
        let mut result = Ok(());
        value.visit_content_ids(&mut |kind, key| {
            if result.is_ok() {
                result = self.check_key(kind, key, &source);
            }
        });
        result
    }

    pub(super) fn bind(&mut self, glyphs: &dyn Fn(char) -> bool) -> Result {
        for (_, table) in &mut self.types {
            table.bind(&mut self.tiles, &mut self.tile_names, glyphs)?;
        }
        for (_, table) in &self.types {
            table.validate(self)?;
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<Arc<Self>> {
        for (_, table) in &self.types {
            table.validate_game(&self)?;
        }
        self.spellings = BTreeMap::new();
        Ok(Arc::new_cyclic(|published| {
            self.published = std::sync::Weak::clone(published);
            self
        }))
    }
}

// A test fixture supplies a key without the source spelling that RON has.
// On a refusal, recognize a missing letter in a short, local record name.
// Otherwise show an example from the right table, without claiming a match.
fn unknown_key(key: u128, table: Option<&dyn Table>) -> String {
    let mut reason = format!("record ID {key:032x} does not name an existing record");
    let Some(table) = table else {
        return reason;
    };
    let mut example = None;
    let mut shorter = String::new();
    for name in table.names().take(32).filter(|name| name.len() <= 32) {
        example.get_or_insert(name);
        for (start, letter) in name.char_indices() {
            shorter.clear();
            shorter.push_str(&name[..start]);
            shorter.push_str(&name[start + letter.len_utf8()..]);
            if schema_id(&shorter, &[]) == key {
                return missing("record", &shorter, Some(name));
            }
        }
    }
    if let Some(name) = example {
        use std::fmt::Write;
        write!(&mut reason, ". One available name is {name:?}").expect("writing to a string");
    }
    reason
}

pub(crate) fn nearest<'a>(name: &str, choices: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    // A name in the wrong case is the right name all but typed.
    let asked = name.to_lowercase();
    let apart = |choice: &str| crate::error::edit_distance(&asked, &choice.to_lowercase());
    choices.min_by_key(|choice| (apart(choice), *choice))
}

pub(crate) fn missing(kind: &str, name: &str, nearest: Option<&str>) -> String {
    nearest.map_or_else(
        || format!("unknown {kind} {name:?}"),
        |nearest| format!("unknown {kind} {name:?}; nearest name is {nearest:?}"),
    )
}
