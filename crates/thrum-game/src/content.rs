use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
    marker::PhantomData,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::{
    Data, Error, Result,
    data::{DataReader, DataWriter, InvalidData, schema_id},
    names::type_name,
};

mod catalog;
mod check;
mod compile;
mod fields;
mod input;
pub use catalog::Catalog;
use catalog::Table;
pub(crate) use catalog::{missing, nearest};
pub use check::FieldCheck;
use input::DecodeNames;
pub use input::{ContentField, ContentFields, ContentInput, ContentShape, written};

/// A record read by the rules. Derive this on the type stored in a RON file.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Content)]
/// struct Enemy { speed: Num }
/// ```
pub trait ContentType: ContentField {
    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Content)] struct Enemy;
    /// assert_ne!(<Enemy as thrum::ContentType>::SCHEMA, 0);
    /// ```
    const SCHEMA: u128;

    /// A record kind in a save survives a move to another module.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Content)] struct Enemy;
    /// assert_ne!(<Enemy as thrum::ContentType>::SAVED_KIND, 0);
    /// ```
    #[doc(hidden)]
    const SAVED_KIND: u128 = Self::SCHEMA;

    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Content)] struct Enemy;
    /// assert!(thrum::ContentType::validate(&Enemy, &thrum::__derive::ContentCatalog::default()).is_ok());
    /// ```
    fn validate(&self, _: &Catalog) -> Result {
        Ok(())
    }
}

impl FieldCheck<'_> {
    /// Run a record's validator in the final startup pass.
    ///
    /// # Errors
    /// The record's validator refused its value.
    ///
    /// ```
    /// use thrum::{ContentType, __derive::FieldCheck};
    /// fn check(value: &impl ContentType, fields: &FieldCheck) -> thrum::Result {
    ///     fields.record(value)
    /// }
    /// ```
    pub fn record(&self, value: &impl ContentType) -> Result {
        if self.at_root() {
            return Ok(()); // The catalog calls the root's validator directly.
        }
        self.validate_record(value)
    }

    fn validate_record(&self, value: &impl ContentType) -> Result {
        self.validate_game(|catalog| value.validate(catalog))
    }
}

/// The stable name of a record of type `T`.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Content)] struct Enemy { speed: Num }
/// let _id = test_id::<Enemy>("bat");
/// ```
pub struct Id<T> {
    // The full ID counts towards a kept row's heap budget even if the field
    // is absent. Keep spelling hints in the catalog, outside the ID.
    key: u128,
    marker: PhantomData<fn() -> T>,
}

impl<T> Id<T> {
    const fn new(name: &str) -> Self {
        Self {
            key: schema_id(name, &[]),
            marker: PhantomData,
        }
    }

    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// use thrum::__derive::IdDeclaration;
    /// #[derive(Content)] struct Enemy;
    /// let declaration = IdDeclaration::new::<Enemy>("bat", module_path!(), "BAT");
    /// assert_eq!(Id::<Enemy>::__declared(&declaration), test_id("bat"));
    /// ```
    pub const fn __declared(declaration: &IdDeclaration) -> Self {
        Self::new(declaration.name)
    }
}

impl<T> Copy for Id<T> {}
impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> PartialEq for Id<T> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl<T> Eq for Id<T> {}
impl<T> std::fmt::Debug for Id<T> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("Id").field(&self.key).finish()
    }
}

impl<T: ContentType> Data for Id<T> {
    const SCHEMA: &'static str = "thrum::Id";
    const SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[T::SCHEMA]);
    const SAVED_ID: u128 = schema_id(Self::SCHEMA, &[T::SAVED_KIND]);
    const SAVED_WITH_CONTENT_PATHS: u128 = Self::SCHEMA_ID;
    const MAX_ENCODED_BYTES: usize = 16;

    fn __spatial_content(path: &mut Vec<TypeId>) -> bool {
        T::declares_spatial(path)
    }

    fn same_encoding(&self, other: &Self) -> bool {
        self == other
    }
    fn write(&self, out: &mut DataWriter<'_, '_>) {
        out.content_id(TypeId::of::<T>(), self.key);
        self.key.write(out);
    }

    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::dev::FieldValue {
        self.key.dev_read()
    }

    #[cfg(feature = "dev")]
    fn dev_decode(
        value: &crate::dev::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> Result<Self> {
        let key = u128::dev_decode(value, content)?;
        Ok(Self {
            key,
            marker: PhantomData,
        })
    }

    fn read(input: &mut DataReader<'_, '_>) -> std::result::Result<Self, InvalidData> {
        let key = u128::read(input)?;
        input.record(TypeId::of::<T>(), key)?;
        Ok(Self {
            key,
            marker: PhantomData,
        })
    }
}

/// Name a record provided by a windowless test fixture.
/// An ID in starting data must resolve to a fixture or an authored record.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Content)] struct Enemy;
/// assert_eq!(test_id::<Enemy>("bat"), test_id::<Enemy>("bat"));
/// ```
pub fn test_id<T: ContentType>(name: &str) -> Id<T> {
    Id::new(name)
}

pub use crate::ids::content::IdDeclaration;

impl IdDeclaration {
    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Content)] struct Enemy;
    /// let _ = thrum::__derive::IdDeclaration::new::<Enemy>("bat", module_path!(), "BAT");
    /// ```
    pub const fn new<T: ContentType>(
        name: &'static str,
        location: &'static str,
        constant: &'static str,
    ) -> Self {
        Self {
            name,
            location,
            constant,
            kind: TypeId::of::<T>,
            water: || T::declares_water(&mut Vec::new()),
            spatial: || T::declares_spatial(&mut Vec::new()),
        }
    }

    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// use thrum::__derive::IdDeclaration;
    /// let _: fn(&'static IdDeclaration) = IdDeclaration::register;
    /// ```
    pub fn register(&'static self) {
        crate::library::register_id(self);
    }
}

/// Run a function before `main` of the program or library that holds this code.
///
/// ```standalone_crate
/// extern "C" fn early() {}
/// thrum::__at_startup!(early);
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __at_startup {
    ($register:ident) => {
        // Each section contains C-ABI startup functions with static storage.
        #[used]
        #[cfg_attr(
            target_vendor = "apple",
            unsafe(link_section = "__DATA,__mod_init_func,mod_init_funcs")
        )]
        #[cfg_attr(
            any(target_os = "linux", target_os = "android", target_family = "wasm"),
            unsafe(link_section = ".init_array")
        )]
        #[cfg_attr(windows, unsafe(link_section = ".CRT$XCU"))]
        static REGISTER: extern "C" fn() = $register;
    };
}

/// Declare typed record names that startup checks even in untaken rule branches.
///
/// ```standalone_crate
/// use thrum::prelude::*;
/// #[derive(Content)] struct Enemy;
/// ids! { const BAT: Id<Enemy> = "bat"; }
/// assert_eq!(BAT, test_id::<Enemy>("bat"));
/// fn later(tick: Tick, enemies: Content<'_, Enemy>) {
///     if tick.seconds() > seconds(100) {
///         let _ = enemies.get(BAT);
///     }
/// }
/// let error = Game::new("Untaken ID")
///     .scene(|scene: &mut Scene| scene.rules(later))
///     .test()
///     .err()
///     .expect("the linked ID must resolve before the first tick");
/// assert_eq!(error.code(), "T0602");
/// assert!(error.to_string().contains("BAT"));
/// ```
#[macro_export]
macro_rules! ids {
    ($( $(#[$attribute:meta])* $visibility:vis const $constant:ident: $ty:ty = $name:literal;)+) => {$(
        $(#[$attribute])*
        $visibility const $constant: $ty = {
            static DECLARATION: $crate::__derive::IdDeclaration = <$ty>::__declare(
                $name, concat!(module_path!(), " at ", file!(), ":", line!()), stringify!($constant),
            );
            extern "C" fn register() { DECLARATION.register(); }

            $crate::__at_startup!(register);
            <$ty>::__declared(&DECLARATION)
        };
    )+};
}

impl<T: ContentType> Id<T> {
    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Content)] struct Enemy;
    /// let _ = Id::<Enemy>::__declare("bat", module_path!(), "BAT");
    /// ```
    pub const fn __declare(
        name: &'static str,
        location: &'static str,
        constant: &'static str,
    ) -> IdDeclaration {
        IdDeclaration::new::<T>(name, location, constant)
    }
}

enum RecordData<T> {
    Loaded(T),
    Fixture(Arc<T>),
}

impl<T> RecordData<T> {
    fn get(&self) -> &T {
        match self {
            Self::Loaded(data) => data,
            Self::Fixture(data) => data,
        }
    }
}

struct Record<T> {
    id: Id<T>,
    name: String,
    source: String,
    data: RecordData<T>,
}

struct Records<T> {
    entries: Vec<Record<T>>,
    by_id: BTreeMap<u128, usize>,
}

// Keep index construction shared too. Generating the tree's insertion
// machinery in the game would charge even an unrelated UI edit for it.
fn bind_id(by_id: &mut BTreeMap<u128, usize>, key: u128, index: usize, source: &str) -> Result {
    if by_id.insert(key, index).is_some() {
        return Err(Error::invalid(source, "duplicate content identity"));
    }
    Ok(())
}

impl<T> Default for Records<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            by_id: BTreeMap::new(),
        }
    }
}

impl<T: ContentType> Table for Records<T> {
    fn kind() -> TypeId {
        TypeId::of::<T>()
    }
    fn any(&self) -> &dyn Any {
        self
    }
    fn any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn names(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        Box::new(self.entries.iter().map(|record| record.name.as_str()))
    }
    fn name_of(&self, key: u128) -> Option<&str> {
        Some(self.entries[*self.by_id.get(&key)?].name.as_str())
    }

    fn bind(
        &mut self,
        tiles: &mut BTreeMap<u128, crate::Tilemap>,
        tile_names: &mut BTreeMap<u128, String>,
        glyphs: &dyn Fn(char) -> bool,
    ) -> Result {
        for (index, record) in self.entries.iter_mut().enumerate() {
            bind_id(&mut self.by_id, record.id.key, index, &record.source)?;
            // Shared fixtures have already bound their immutable tile keys.
            if let RecordData::Loaded(data) = &mut record.data {
                let mut check = FieldCheck::bind(
                    &record.source,
                    schema_id(&record.name, &[T::SCHEMA]),
                    tiles,
                    tile_names,
                    Some(glyphs),
                );
                data.check(&mut check)?;
            }
        }
        Ok(())
    }

    fn validate(&self, catalog: &Catalog) -> Result {
        for record in &self.entries {
            let mut check = FieldCheck::validate(&record.source, catalog);
            record.data.get().references(&mut check)?;
        }
        Ok(())
    }

    fn validate_game(&self, catalog: &Catalog) -> Result {
        for record in &self.entries {
            let mut check = FieldCheck::game_validators(&record.source, catalog);
            check.validate_record(record.data.get())?;
            record.data.get().references(&mut check)?;
        }
        Ok(())
    }
}

/// Only successful property decodes contribute tool spellings. Rejected
/// alternative encodings and property reads while spawning stay local.
#[cfg(not(thrum_flat))]
#[derive(Default)]
pub(crate) struct PropertyNames {
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
}

#[cfg(not(thrum_flat))]
pub(crate) fn property<T: ContentField>(
    text: &str,
    prefabs: &crate::ids::prefab::PrefabNames,
    accepted: &mut PropertyNames,
) -> Result<T> {
    let names = DecodeNames {
        prefabs,
        #[cfg(feature = "dev")]
        layers: std::cell::RefCell::default(),
        spellings: std::cell::RefCell::default(),
    };
    let value = T::decode(ContentInput::in_catalog(text, &names))?;
    #[cfg(feature = "dev")]
    accepted.layers.include(&names.layers.into_inner());
    #[cfg(not(feature = "dev"))]
    let _ = accepted;
    Ok(value)
}

impl Catalog {
    pub(crate) fn read<T: ContentType>(&self) -> Content<'_, T> {
        Content {
            table: self.table(),
        }
    }
}

pub(crate) struct Source {
    pub(crate) water: bool,
    pub(crate) spatial: bool,
    folder: PathBuf,
    #[cfg(all(target_os = "macos", thrum_play, feature = "dev"))]
    trace_records: Option<Arc<BTreeMap<String, String>>>,
    load: fn(&Path, Option<&BTreeMap<String, String>>, &mut Catalog) -> Result,
    id: TypeId,
    name: &'static str,
    #[cfg(feature = "multiplayer")]
    schema: u128,
}

impl Source {
    pub(crate) fn of<T: ContentType>(folder: impl AsRef<Path>) -> Self {
        let folder = folder.as_ref();
        let folder = if folder.is_absolute() || folder.starts_with("assets") {
            folder.to_path_buf()
        } else {
            Path::new("assets/content").join(folder)
        };
        Self {
            folder,
            #[cfg(all(target_os = "macos", thrum_play, feature = "dev"))]
            trace_records: None,
            load: load::<T>,
            water: T::declares_water(&mut Vec::new()),
            spatial: T::declares_spatial(&mut Vec::new()),
            id: TypeId::of::<T>(),
            name: crate::names::registered::<T>(),
            #[cfg(feature = "multiplayer")]
            schema: T::SCHEMA,
        }
    }

    /// Only SDK-managed records are in the live edition. Keep the normal
    /// filesystem lookup for a game that supplies its own directory.
    #[cfg(all(target_os = "macos", thrum_play, feature = "dev"))]
    pub(crate) fn trace_from(&mut self, root: &Path, records: &Arc<BTreeMap<String, String>>) {
        let folder = self.folder.strip_prefix(root).unwrap_or(&self.folder);
        if folder.starts_with("assets/content")
            && !folder
                .components()
                .any(|c| c == std::path::Component::ParentDir)
        {
            // An absolute path into the game and the usual relative path
            // refer to the same entry in the accepted content catalog.
            self.folder = folder.to_owned();
            self.trace_records = Some(Arc::clone(records));
        }
    }

    /// The type of the records, its name and their folder.
    pub(crate) fn records(&self) -> (TypeId, &'static str, PathBuf) {
        (self.id, self.name, self.folder.clone())
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn match_source(&self) -> (std::borrow::Cow<'static, str>, u128, &Path) {
        (
            crate::names::presented(self.name),
            self.schema,
            &self.folder,
        )
    }
}

/// The folders under `root` that hold records and that no source reads, with how many each holds.
pub(crate) fn unlisted(root: &Path, sources: &[Source]) -> Vec<(PathBuf, usize)> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        let mut records = 0;
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|ext| ext == "ron") {
                records += 1;
            }
        }
        let same = |source: &Source| {
            source.folder == folder
                || matches!((source.folder.canonicalize(), folder.canonicalize()),
                    (Ok(listed), Ok(folder)) if listed == folder)
        };
        if records > 0 && !sources.iter().any(same) {
            found.push((folder, records));
        }
    }
    found.sort();
    found
}

type Insert = dyn Fn(&mut Catalog, &dyn Fn(char) -> bool) -> Result + Send + Sync;

#[derive(Clone)]
pub(crate) struct Fixture(Arc<Insert>);

enum FixtureValue<T> {
    Authored(T),
    Bound(
        Arc<T>,
        BTreeMap<u128, crate::Tilemap>,
        BTreeMap<u128, String>,
    ),
}

impl Fixture {
    pub(crate) fn of<T: ContentType>(name: String, data: T) -> Self {
        let value = Mutex::new(Some(FixtureValue::Authored(data)));
        let source = format!("fixture {name}");
        let id = Id::new(&name);
        Self(Arc::new(move |catalog, glyphs| {
            let mut value = value.lock().expect("content fixture");
            if matches!(*value, Some(FixtureValue::Authored(_))) {
                let Some(FixtureValue::Authored(mut data)) = value.take() else {
                    unreachable!()
                };
                // A fixture need not implement Clone. Bind its stable tile keys
                // once, then share only its immutable record and tile values.
                let mut tiles = BTreeMap::new();
                let mut tile_names = BTreeMap::new();
                let bound = data.check(&mut FieldCheck::bind(
                    &source,
                    schema_id(&name, &[T::SCHEMA]),
                    &mut tiles,
                    &mut tile_names,
                    None,
                ));
                if let Err(error) = bound {
                    *value = Some(FixtureValue::Authored(data));
                    return Err(error);
                }
                *value = Some(FixtureValue::Bound(Arc::new(data), tiles, tile_names));
            }
            let Some(FixtureValue::Bound(data, tiles, tile_names)) = &*value else {
                unreachable!("fixture is bound");
            };
            for (&key, map) in tiles {
                check::check_glyphs(map, glyphs, || source.clone())?;
                catalog.tiles.insert(key, map.clone());
            }
            for (&key, location) in tile_names {
                catalog.tile_names.insert(key, location.clone());
            }
            insert(
                catalog,
                Record {
                    id,
                    source: source.clone(),
                    name: name.clone(),
                    data: RecordData::Fixture(Arc::clone(data)),
                },
            )
        }))
    }
}

fn load<T: ContentType>(
    folder: &Path,
    embedded: Option<&BTreeMap<String, String>>,
    catalog: &mut Catalog,
) -> Result {
    catalog.table_mut::<Records<T>>();
    load_records(folder, embedded, catalog, load_record::<T>)
}

// The choice of decoder is typed. Filesystem traversal, sorting and the
// embedded-file filter are identical for every record type a game declares.
fn load_records(
    folder: &Path,
    embedded: Option<&BTreeMap<String, String>>,
    catalog: &mut Catalog,
    decode: fn(&Path, &str, &mut Catalog) -> Result,
) -> Result {
    if let Some(files) = embedded {
        for (path, text) in files {
            let path = Path::new(path);
            if path.parent() == Some(folder)
                && path.extension().and_then(|ext| ext.to_str()) == Some("ron")
            {
                decode(path, text, catalog)?;
            }
        }
        return Ok(());
    }
    let fs_error = |error: std::io::Error| {
        Error::refused(
            "T0600",
            folder.display().to_string(),
            error.to_string(),
            "Put the content folder under assets/content or correct its path.",
        )
    };
    let mut paths = std::fs::read_dir(folder)
        .map_err(fs_error)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(fs_error)?;
    paths.sort();
    for path in paths {
        if path.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|error| {
            Error::refused(
                "T0600",
                path.display().to_string(),
                error.to_string(),
                "Make the content file readable UTF-8.",
            )
        })?;
        decode(&path, &text, catalog)?;
    }
    Ok(())
}

fn load_record<T: ContentType>(path: &Path, text: &str, catalog: &mut Catalog) -> Result {
    let source = path.display().to_string();
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| {
            Error::refused(
                "T0600",
                &source,
                "record name is not UTF-8",
                "Rename the content file.",
            )
        })?
        .to_owned();
    let names = DecodeNames {
        prefabs: &catalog.prefabs,
        #[cfg(feature = "dev")]
        layers: std::cell::RefCell::new(std::mem::take(&mut catalog.layers)),
        spellings: std::cell::RefCell::new(std::mem::take(&mut catalog.spellings)),
    };
    let data = T::decode(ContentInput::in_catalog(text, &names)).map_err(|error| {
        let (code, location, cause) = match error {
            Error::Invalid { object, cause, .. } if !object.is_empty() => {
                ("T0601", format!("{source} field {object}"), cause)
            }
            Error::Invalid { cause, .. } => ("T0601", source.clone(), cause),
            other @ Error::Refused(_) => (other.code(), source.clone(), other.to_string()),
        };
        Error::refused(
            code,
            location,
            cause,
            "Correct the named field in the RON record.",
        )
    })?;
    #[cfg(feature = "dev")]
    {
        catalog.layers = names.layers.into_inner();
    }
    catalog.spellings = names.spellings.into_inner();
    // Hash the bytes this catalog loaded, not a second read of the source.
    #[cfg(feature = "multiplayer")]
    let record = (type_name::<T>(), T::SCHEMA, name.clone());
    insert(
        catalog,
        Record::<T> {
            id: Id::new(&name),
            name,
            source,
            data: RecordData::Loaded(data),
        },
    )?;
    #[cfg(feature = "multiplayer")]
    {
        use sha2::{Digest, Sha256};
        catalog
            .match_records
            .insert(record, Sha256::digest(text.as_bytes()).into());
    }
    Ok(())
}

fn insert<T: ContentType>(catalog: &mut Catalog, record: Record<T>) -> Result {
    let records = &mut catalog.table_mut::<Records<T>>().entries;
    // Files normally arrive in name order. Append those directly. Fixtures,
    // multiple folders and a file stem shorter than its neighbours may
    // interleave. Locate their slot during the duplicate check, avoiding a
    // scan for every record and a separate sort compiled for each game type.
    if records.last().is_none_or(|last| last.name < record.name) {
        records.push(record);
        return Ok(());
    }
    let Err(index) = records.binary_search_by(|known| known.name.cmp(&record.name)) else {
        return Err(Error::refused(
            "T0600",
            &record.source,
            "duplicate record name",
            "Use a unique name for each record of this type.",
        ));
    };
    records.insert(index, record);
    Ok(())
}

/// A read-only view of the game's records of one type.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Content)] struct Enemy;
/// fn enemy_count(enemies: Content<Enemy>) -> usize { enemies.iter().count() }
/// ```
pub struct Content<'t, T> {
    table: Option<&'t Records<T>>,
}

impl<T> Clone for Content<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Content<'_, T> {}

impl<'t, T: ContentType> Content<'t, T> {
    /// Read a record by its checked ID.
    ///
    /// # Panics
    /// The ID was supplied by a test without a matching fixture or file.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # #[derive(Content)] struct Enemy { hp: u32 }
    /// fn hp(enemies: Content<Enemy>, bat: Id<Enemy>) -> u32 { enemies.get(bat).hp }
    /// ```
    pub fn get(self, id: Id<T>) -> &'t T {
        self.by_id(id)
            .unwrap_or_else(|| panic!("missing content ID for {}", type_name::<T>()))
    }

    pub(crate) fn by_id(self, id: Id<T>) -> Option<&'t T> {
        let table = self.table?;
        table
            .by_id
            .get(&id.key)
            .map(|&index| table.entries[index].data.get())
    }

    fn entries(self) -> &'t [Record<T>] {
        self.table.map_or(&[], |table| &table.entries)
    }

    /// Look up a name read at runtime.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # #[derive(Content)] struct Enemy;
    /// fn find_bat(enemies: Content<Enemy>) -> Option<Id<Enemy>> { enemies.find("bat") }
    /// ```
    pub fn find(self, name: &str) -> Option<Id<T>> {
        let entries = self.entries();
        entries
            .binary_search_by(|record| record.name.as_str().cmp(name))
            .ok()
            .map(|index| entries[index].id)
    }

    /// Visit records in name order.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # #[derive(Content)] struct Enemy;
    /// fn count(enemies: Content<Enemy>) -> usize { enemies.iter().len() }
    /// ```
    pub fn iter(self) -> impl ExactSizeIterator<Item = (Id<T>, &'t T)> {
        self.entries()
            .iter()
            .map(|record| (record.id, record.data.get()))
    }
}

#[doc(hidden)]
///
/// ```
/// use thrum::prelude::*;
/// let _ = thrum::__derive::ValidateContent::validate(|_: &u32| Ok(()), &5, &thrum::__derive::ContentCatalog::default());
/// ```
pub trait ValidateContent<T, M> {
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _ = thrum::__derive::ValidateContent::validate(|_: &u32| Ok(()), &5, &thrum::__derive::ContentCatalog::default());
    /// ```
    fn validate(self, value: &T, catalog: &Catalog) -> Result;
}

macro_rules! validators {
    ($(($($kind:ident),*)),+ $(,)?) => {$(
        impl<F, T, $($kind: ContentType,)*> ValidateContent<T, ($($kind,)*)> for F
        where F: FnOnce(&T, $(Content<'_, $kind>),*) -> Result
        {
            fn validate(self, value: &T, _catalog: &Catalog) -> Result {
                self(value, $(_catalog.read::<$kind>()),*)
            }
        }
    )+};
}

validators!((), (A), (A, B), (A, B, C), (A, B, C, D));

#[cfg(test)]
mod tests {
    use super::{Source, unlisted};

    #[test]
    fn missing_fixture_guidance_uses_only_the_right_table() {
        use crate::{Content, Game, Id, Resource, Scene, test_id};
        #[derive(Content)]
        struct Mammal;
        #[derive(Resource)]
        struct Selection(Id<Bird>);

        let refusal = |name: &str, earlier: usize| {
            let mut setup = Game::new("Fixture names")
                .resource(Selection(test_id(name)))
                .scene(|_: &mut Scene| {})
                .test_setup()
                .with_content("bat", Mammal)
                .with_content("wíng", Bird);
            for index in 0..earlier {
                setup = setup.with_content(format!("bird{index:02}"), Bird);
            }
            let error = setup.start().err().expect("unresolved bird fixture");
            assert_eq!(error.code(), "T0602");
            error.to_string()
        };

        let missing = refusal("wng", 0);
        assert!(missing.contains("unknown record \"wng\""));
        assert!(missing.contains("nearest name is \"wíng\""));

        let wrong_kind = refusal("bt", 0);
        assert!(wrong_kind.contains("Selection"));
        assert!(wrong_kind.contains("record ID"));
        assert!(wrong_kind.contains("\"wíng\""));
        assert!(!wrong_kind.contains("\"bat\""));

        let later = refusal("wng", 32);
        assert!(later.contains("record ID"));
        assert!(later.contains("\"bird00\""));
        assert!(later.contains("with_content"));
    }

    #[test]
    fn catalog_values_keep_their_recorded_names() {
        use super::{Catalog, FieldCheck, IdDeclaration};
        assert_eq!(
            crate::names::type_name::<(Catalog, IdDeclaration, FieldCheck<'_>)>(),
            "(thrum::content::Catalog, thrum::content::IdDeclaration, thrum::content::fields::FieldCheck<'_>)"
        );
    }

    #[test]
    fn each_game_reads_its_own_binding_for_the_same_record() -> crate::Result {
        use crate::{Content, Game, Scene, TestGame};
        #[derive(Content)]
        struct Enemy {
            speed: u32,
        }
        let setup = |speed| {
            Game::new("Independent libraries")
                .scene(|_: &mut Scene| {})
                .test_setup()
                .with_content("wing", Enemy { speed })
        };
        let read = |game: &mut TestGame| {
            game.run(|enemies: Content<'_, Enemy>| enemies.get(super::test_id("wing")).speed)
        };
        let mut first = setup(4).start()?;
        assert_eq!(read(&mut first)?, 4);
        let mut second = setup(9).start()?;
        assert!(
            setup(2)
                .with_content("wing", Enemy { speed: 0 })
                .start()
                .is_err()
        );
        for _ in 0..3 {
            first.step()?;
            second.step()?;
            assert_eq!(read(&mut second)?, 9);
            assert_eq!(read(&mut first)?, 4);
        }
        Ok(())
    }

    #[test]
    fn a_folder_of_records_that_the_game_never_loads_is_found() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("thrum-unlisted-{}", std::process::id()));
        for (folder, file) in [
            ("fish", "carp.ron"),
            ("birds", "jay.ron"),
            ("fish/art", "a.png"),
        ] {
            std::fs::create_dir_all(root.join(folder))?;
            std::fs::write(root.join(folder).join(file), "()")?;
        }
        let found = unlisted(&root, &[Source::of::<Bird>(root.join("birds"))]);
        std::fs::remove_dir_all(&root)?;
        assert_eq!(found, [(root.join("fish"), 1)]);
        Ok(())
    }

    #[derive(crate::Content)]
    struct Bird;
}
