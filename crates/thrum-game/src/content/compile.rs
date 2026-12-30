//! Resolve a candidate in order. Bind its records before checking references,
//! then validate all declared constants, initial data and prefab contents
//! before running the game's validators.

use super::{Catalog, Fixture, Source};
use crate::Result;
use std::{collections::BTreeMap, sync::Arc};

impl Catalog {
    pub(crate) fn compile<'a>(
        self,
        sources: Vec<Source>,
        fixtures: Vec<Fixture>,
        embedded: Option<&BTreeMap<String, String>>,
        initial_values: impl Iterator<Item = &'a dyn crate::data::value::Value>,
        prefabs: &crate::prefab::Catalog,
        library_set: usize,
        glyphs: impl Fn(char) -> bool,
    ) -> Result<Arc<Self>> {
        let mut result = self;
        result.prefabs = Arc::clone(&prefabs.names);
        for source in sources {
            #[cfg(all(target_os = "macos", thrum_play, feature = "dev"))]
            let embedded = source.trace_records.as_deref().or(embedded);
            (source.load)(&source.folder, embedded, &mut result)?;
        }
        for fixture in fixtures {
            (fixture.0)(&mut result, &glyphs)?;
        }
        result.bind(&glyphs)?;
        let mut declarations = crate::library::ids(library_set);
        declarations.sort_by_key(|id| (id.location, id.constant));
        for id in declarations {
            result.check_id(
                (id.kind)(),
                id.name,
                &format!("{} at {}", id.constant, id.location),
            )?;
        }
        for value in initial_values {
            result.check_value(value, || value.label().to_owned())?;
        }
        prefabs.check_content(&result)?;
        result.finish()
    }
}
