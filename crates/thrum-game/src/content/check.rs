//! Bind the keys of the current field, check its references and then report
//! any refusal from the game's validator with the same field path.

use super::catalog::Catalog;
use crate::{Error, Result, Tilemap};
use std::{any::TypeId, collections::BTreeMap};

enum Stage<'a> {
    Bind {
        key: u128,
        tiles: &'a mut BTreeMap<u128, Tilemap>,
        tile_names: &'a mut BTreeMap<u128, String>,
    },
    Validate(&'a Catalog),
    GameValidators(&'a Catalog),
}

#[doc(hidden)]
///
/// ```
/// use thrum::__derive::FieldCheck;
/// fn check(fields: &mut FieldCheck) -> thrum::Result { fields.field("speed", |_| Ok(())) }
/// ```
pub struct FieldCheck<'a> {
    source: &'a str,
    path: String,
    stage: Stage<'a>,
    glyphs: Option<&'a dyn Fn(char) -> bool>,
}

impl<'a> FieldCheck<'a> {
    pub(super) fn bind(
        source: &'a str,
        key: u128,
        tiles: &'a mut BTreeMap<u128, Tilemap>,
        tile_names: &'a mut BTreeMap<u128, String>,
        glyphs: Option<&'a dyn Fn(char) -> bool>,
    ) -> Self {
        Self {
            source,
            path: String::new(),
            stage: Stage::Bind {
                key,
                tiles,
                tile_names,
            },
            glyphs,
        }
    }

    pub(super) fn validate(source: &'a str, catalog: &'a Catalog) -> Self {
        Self {
            source,
            path: String::new(),
            stage: Stage::Validate(catalog),
            glyphs: None,
        }
    }

    pub(super) fn game_validators(source: &'a str, catalog: &'a Catalog) -> Self {
        Self {
            stage: Stage::GameValidators(catalog),
            ..Self::validate(source, catalog)
        }
    }

    pub(super) fn at_root(&self) -> bool {
        self.path.is_empty()
    }

    pub(super) fn validate_game(&self, validate: impl FnOnce(&Catalog) -> Result) -> Result {
        let Stage::GameValidators(catalog) = &self.stage else {
            return Ok(());
        };
        validate(catalog).map_err(|error| {
            let (object, cause) = match error {
                Error::Invalid { object, cause, .. } => {
                    let field = if self.path.is_empty() {
                        object
                    } else {
                        format!("{}.{object}", self.path)
                    };
                    (format!("{} field {field}", self.source), cause)
                }
                other @ Error::Refused(_) => {
                    let object = if self.path.is_empty() {
                        self.source.to_owned()
                    } else {
                        self.location()
                    };
                    (object, other.to_string())
                }
            };
            Error::refused(
                "T0605",
                object,
                cause,
                "Correct the record to meet the content validator.",
            )
        })
    }

    ///
    /// ```
    /// use thrum::__derive::FieldCheck;
    /// fn check(fields: &mut FieldCheck) -> thrum::Result { fields.field("speed", |_| Ok(())) }
    /// ```
    ///
    /// # Errors
    /// The supplied check refused this field.
    pub fn field(&mut self, field: &str, check: impl FnOnce(&mut Self) -> Result) -> Result {
        let end = self.path.len();
        if end > 0 {
            self.path.push('.');
        }
        self.path.push_str(field);
        let result = check(self);
        self.path.truncate(end);
        result
    }

    pub(super) fn index(
        &mut self,
        index: usize,
        check: impl FnOnce(&mut Self) -> Result,
    ) -> Result {
        use std::fmt::Write;
        let end = self.path.len();
        write!(&mut self.path, "[{index}]").expect("string formatting");
        let result = check(self);
        self.path.truncate(end);
        result
    }

    fn location(&self) -> String {
        format!("{} field {}", self.source, self.path)
    }

    pub(crate) fn map(&mut self, map: &mut Tilemap) -> Result {
        if let Some(glyphs) = self.glyphs {
            check_glyphs(map, glyphs, || self.location())?;
        }
        if let Stage::Bind {
            key,
            tiles,
            tile_names,
        } = &mut self.stage
        {
            let location = format!("{} field {}", self.source, self.path);
            let key = crate::data::schema_hash(*key, self.path.as_bytes());
            map.bind(key);
            tiles.insert(key, map.clone());
            tile_names.insert(key, location);
        }
        Ok(())
    }

    pub(super) fn id(&self, kind: TypeId, key: u128, fixture: Option<&str>) -> Result {
        let Stage::Validate(catalog) = &self.stage else {
            return Ok(());
        };
        if let Some(name) = catalog.spellings.get(&(kind, key)) {
            catalog.check_id(kind, name, &self.location())
        } else {
            catalog.check_key(kind, key, fixture, || self.location())
        }
    }
}

pub(super) fn check_glyphs(
    map: &Tilemap,
    names: &dyn Fn(char) -> bool,
    location: impl FnOnce() -> String,
) -> Result {
    for (cell, glyph) in map.cells() {
        if glyph != ' ' && !names(glyph) {
            return Err(Error::refused(
                "T0604",
                location(),
                format!("unknown glyph {glyph:?} at cell {cell:?}"),
                "Declare this glyph in the scene's Tileset or replace it in the map.",
            ));
        }
    }
    Ok(())
}
