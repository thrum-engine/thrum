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
        fixture: Option<&str>,
        source: impl FnOnce() -> String,
    ) -> Result {
        if self.has_record(kind, key) {
            return Ok(());
        }
        if let Some(name) = fixture {
            return self.check_id(kind, name, &source());
        }
        Err(Error::refused(
            "T0602",
            source(),
            format!("record ID {key:032x} does not name an existing record"),
            "Use the name of an existing RON record or add that record.",
        ))
    }

    pub(crate) fn check_value(
        &self,
        value: &dyn crate::data::value::Value,
        source: impl Fn() -> String,
    ) -> Result {
        let mut result = Ok(());
        value.visit_content_ids(&mut |kind, key, fixture| {
            if result.is_ok() {
                result = self.check_key(kind, key, fixture, &source);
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
        Ok(Arc::new(self))
    }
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
