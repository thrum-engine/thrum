use std::fmt::Debug;

use thrum_core::profile::{Digest, StateDecode, StateDecodeError, StateEncode, StateReader};

pub(crate) mod archive;
#[cfg(test)]
mod identity;
pub(crate) mod image;
pub(crate) mod value;

/// Epoch 2 pins SDK type names and strips Rust presentation from authored schemas.
/// Negotiated by peers. Save formats and the world image byte layout are independent.
#[cfg(any(test, feature = "multiplayer"))]
pub(crate) const WORLD_DIGEST_EPOCH: u32 = 2;

/// A private constructor for names reserved to the engine by its derives.
pub(crate) const fn engine_schema(name: &'static str) -> &'static str {
    name
}

/// Export looks through the type even when the game supplies no values.
pub(crate) fn needs_spatial_set<T: Data>() -> bool {
    T::SPATIAL || T::__spatial_content(&mut Vec::new())
}

/// A value with a deterministic world representation.
/// ```
/// use thrum::Data;
/// #[derive(Data)]
/// struct Points(u32);
/// assert_eq!(Points(4), Points(4).clone());
/// ```
#[diagnostic::on_unimplemented(
    message = "T0101: `{Self}` cannot be held in Thrum world data",
    label = "this field has no portable world representation",
    note = "use a fixed-width integer, Num, or a bounded value built from Data fields"
)]
pub trait Data: Clone + Debug + PartialEq + Send + Sync + 'static {
    /// Stable identity of the type and its field declaration.
    /// ```
    /// use thrum::Data;
    /// assert_ne!(u32::SCHEMA, i32::SCHEMA);
    /// ```
    #[doc(hidden)]
    const SCHEMA: &'static str;

    /// A direct field that needs the 3D simulation, before following content IDs.
    /// This capability follows fields independently of the schema and wire layout.
    /// ```
    /// use thrum::Data;
    /// assert!(<Option<thrum::Body3d>>::SPATIAL);
    /// ```
    #[doc(hidden)]
    const SPATIAL: bool = false;

    /// Follow content IDs in the declaration, including absent fields. A record
    /// can lead back to itself, so keep its active path across data fields.
    /// ```
    /// use thrum::Data;
    /// assert!(!u32::__spatial_content(&mut Vec::new()));
    /// ```
    #[doc(hidden)]
    fn __spatial_content(_: &mut Vec<std::any::TypeId>) -> bool {
        false
    }

    /// Fingerprint of the declaration and the resolved field schemas.
    /// ```
    /// use thrum::Data;
    /// assert_ne!(<[u32; 2]>::SCHEMA_ID, <[u32; 3]>::SCHEMA_ID);
    /// ```
    #[doc(hidden)]
    const SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[]);

    /// Legacy declaration used only to read a save from before durable layouts.
    /// ```
    /// assert!(!<thrum::Num as thrum::Data>::FORMER_SCHEMA.is_empty());
    /// ```
    #[doc(hidden)]
    const FORMER_SCHEMA: &'static str = Self::SCHEMA;

    /// Legacy field identity for `SaveType::FORMER_LAYOUT` and epoch 1 playback.
    /// ```
    /// assert_ne!(<thrum::Num as thrum::Data>::FORMER_SCHEMA_ID, 0);
    /// ```
    #[doc(hidden)]
    const FORMER_SCHEMA_ID: u128 = Self::SCHEMA_ID;

    /// Identity of the value in a player's save or a recording: its fields' names and types, whatever else
    /// their declaration says.
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Data)] struct Best { score: u32 }
    /// mod later { use thrum::prelude::*; #[derive(Data)] pub struct Best { /** Points. */ pub score: u32 } }
    /// assert_ne!(Best::SCHEMA_ID, later::Best::SCHEMA_ID);
    /// assert_eq!(Best::SAVED_ID, later::Best::SAVED_ID);
    /// ```
    #[doc(hidden)]
    const SAVED_ID: u128 = Self::SCHEMA_ID;

    /// Layout used when an `Id<T>` in a save or recording still included
    /// the module of its record type. Plain fields have the same identity.
    /// ```
    /// use thrum::Data;
    /// assert_eq!(u32::SAVED_WITH_CONTENT_PATHS, u32::SAVED_ID);
    /// ```
    #[doc(hidden)]
    const SAVED_WITH_CONTENT_PATHS: u128 = Self::SAVED_ID;

    /// Additional room for per-instance shader values in an expanded row.
    /// This affects only checkpoint storage, never the authored field bytes.
    /// ```
    /// use thrum::Data;
    /// assert_eq!(u32::__SURFACE_STORAGE, 0);
    /// ```
    #[doc(hidden)]
    const __SURFACE_STORAGE: usize = 0;

    /// Maximum bytes in the portable representation, if bounded.
    /// ```
    /// use thrum::Data;
    /// assert_eq!(u32::MAX_ENCODED_BYTES, 4);
    /// ```
    #[doc(hidden)]
    const MAX_ENCODED_BYTES: usize = usize::MAX;

    /// The room reserved in an authored input before materials could carry
    /// shader parameters. A value using those parameters still has to fit.
    /// ```
    /// use thrum::Data;
    /// assert_eq!(u32::__INPUT_BYTES, 4);
    /// ```
    #[doc(hidden)]
    const __INPUT_BYTES: usize = Self::MAX_ENCODED_BYTES;

    /// Compare the field values as represented in the world encoding.
    /// ```
    /// use thrum::{Data, Num};
    /// assert!(!Num::ZERO.same_encoding(&-Num::ZERO));
    /// ```
    #[doc(hidden)]
    fn same_encoding(&self, other: &Self) -> bool;

    /// Write canonical field values using the SDK's derive machinery.
    /// ```
    /// use thrum::{Data, __derive::DataWriter};
    /// fn write_score(writer: &mut DataWriter<'_, '_>) {
    ///     7_u16.write(writer);
    /// }
    /// ```
    #[doc(hidden)]
    fn write(&self, writer: &mut DataWriter<'_, '_>);

    /// Read canonical field values using the SDK's derive machinery.
    ///
    /// # Errors
    ///
    /// The encoded fields are incomplete or invalid.
    /// ```
    /// use thrum::{Data, __derive::{DataReader, InvalidData}};
    /// fn read_score(reader: &mut DataReader<'_, '_>) -> Result<u16, InvalidData> {
    ///     u16::read(reader)
    /// }
    /// ```
    #[doc(hidden)]
    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData>;

    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn dev_read(&self) -> crate::ids::FieldValue {
        serde_json::Value::String(format!("{self:?}"))
    }

    /// The same value as displayed in one running game. Leaf values need no names.
    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn dev_read_in(&self, _: &crate::ids::layer::LayerNames) -> crate::ids::FieldValue {
        self.dev_read()
    }

    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn dev_field(
        &self,
        field: &[String],
        layers: &crate::ids::layer::LayerNames,
    ) -> crate::Result<crate::ids::FieldValue> {
        crate::ids::value::select_field(self.dev_read_in(layers), field)
    }

    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn dev_edit(
        &mut self,
        field: &[String],
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result {
        if !field.is_empty() {
            return Err(crate::ids::value::field_missing(field));
        }
        *self = Self::dev_decode(value, content)?;
        Ok(())
    }

    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn dev_decode(
        _: &crate::ids::FieldValue,
        _: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result<Self> {
        Err(crate::Error::invalid(
            Self::SCHEMA,
            "cannot construct this field from a dev value",
        ))
    }

    /// The shape of what `dev_read` returns: a type name, or an object of field shapes.
    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn dev_shape() -> crate::ids::FieldValue {
        crate::ids::value::short_type(crate::names::registered::<Self>()).into()
    }

    /// Whether this value contains seats that follow the current roster.
    /// The derive propagates this bit through nested fields.
    /// ```
    /// use thrum::{Data, PerPlayer};
    /// assert!(<Option<PerPlayer<u32>> as Data>::TRACKS_PLAYERS);
    /// ```
    #[doc(hidden)]
    const TRACKS_PLAYERS: bool = false;

    /// Return true only if synchronizing would do nothing. By default a
    /// tracked value gets every callback, even when the roster is unchanged.
    ///
    /// ```
    /// use thrum::{Data, PerPlayer, Players};
    /// fn current(scores: &PerPlayer<u32>, roster: Players<'_>) -> bool {
    ///     scores.__players_current(roster, true)
    /// }
    /// ```
    #[doc(hidden)]
    fn __players_current(&self, _players: impl PlayerSeats, _new_tick: bool) -> bool {
        false
    }

    /// Synchronize seat-indexed resource fields with the current roster.
    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::{Data, PerPlayer, Players};
    /// fn update(tally: &mut PerPlayer<u32>, players: Players<'_>) { tally.update_players(players, true); }
    /// ```
    fn update_players(&mut self, _players: impl PlayerSeats, _new_tick: bool) {}

    /// The value of a resource that comes with the SDK's rule that takes it.
    #[doc(hidden)]
    ///
    /// ```
    /// use thrum::{Data, Num};
    /// assert!(Num::provided().is_none());
    /// ```
    fn provided() -> Option<Self> {
        None
    }
}

/// Bound the part of a kept row due to extra shader inputs. Each variant
/// reports its possible expansion and the minimum size of its other fields.
/// Include array element padding. A smaller painted variant cannot discount
/// an unrelated larger one.
///
/// ```
/// assert_eq!(thrum::__derive::surface_storage::<u128>(&[(8, 0), (0, 16)]), 0);
/// ```
#[doc(hidden)]
pub const fn surface_storage<T>(variants: &[(usize, usize)]) -> usize {
    let (mut extra, mut floor) = (0, 0);
    let mut at = 0;
    while at < variants.len() {
        let (growth, fields) = variants[at];
        if growth > extra {
            extra = growth;
        }
        if fields > floor {
            floor = fields;
        }
        at += 1;
    }
    let padding = align_of::<T>() - 1;
    let stride = extra.saturating_add(padding) & !padding;
    let cap = size_of::<T>().saturating_sub(floor.saturating_add(padding) & !padding);
    if stride < cap { stride } else { cap }
}

pub(crate) use crate::ids::schema_hash;
pub use crate::ids::schema_id;

macro_rules! marker {
    ($name:ident, $doc:literal, $example:literal) => {
        #[doc = $doc]
        #[doc = $example]
        pub trait $name: Data {}
    };
}

/// Data attached to an entity. Deriving a component supplies `Copy` unless
/// `#[component(shared)]` opts into cloning immutable handles.
/// ```
/// #[derive(thrum::Component)]
/// struct Health(u32);
/// let health = Health(7);
/// let copy = health;
/// assert_eq!(health, copy);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a component",
    note = "Put `#[derive(Component)]` on a type of the game's own.",
    note = "`Pose2d` and `Pose3d` are what a picture shows, for a query in a frame function. A rule asks for `Transform2d` or `Transform3d`."
)]
pub trait Component: Data {}

/// A component that a frame query can read directly from the published row.
/// ```
/// #[derive(thrum::Component)] struct Health(u32);
/// fn published<T: thrum::__derive::FrameComponent>() {}
/// published::<Health>();
/// ```
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "T0102: a frame function's query cannot ask for `&{Self}`",
    note = "For a transform, ask for `&Pose2d` or `&Pose3d`, which is where this picture shows the entity. A transform changes only with a tick, so what is drawn from it judders.",
    note = "A type of the game's own needs `#[derive(Component)]`."
)]
pub trait FrameComponent: Component {}

/// An ordinary component a game can write.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "T0232: `{Self}` cannot be written as a game component",
    note = "The SDK assigns Player. To keep a player's identity, store it in a component of the game's own."
)]
///
/// ```
/// use thrum::{Transform2d, __derive::WritableComponent};
/// fn check<T: WritableComponent>() {}
/// check::<Transform2d>();
/// ```
pub trait WritableComponent: Component {
    /// The mutable query item, borrowed for the duration of a rule.
    /// ```
    /// use thrum::{Transform2d, Moving2d, __derive::WritableComponent};
    /// fn movement(at: &mut <Transform2d as WritableComponent>::Edit) -> &mut Moving2d { at }
    /// ```
    #[doc(hidden)]
    type Edit: Send + Sync + 'static;

    /// A transform may still be read through the family view. A rigid
    /// body's shape and pose must agree before the final write.
    /// ```
    /// use thrum::{Transform2d, __derive::WritableComponent};
    /// assert!(<Transform2d as WritableComponent>::BUFFERED);
    /// ```
    #[doc(hidden)]
    const BUFFERED: bool = false;
}

marker!(
    Resource,
    "Data shared by rules in a game or scene.",
    r"
```
use thrum::Resource;
#[derive(Resource)]
struct Score(u32);
```
"
);
marker!(
    Event,
    "Data passed to later rules of the same tick.",
    r"
```
use thrum::Event;
#[derive(Event)]
struct Scored(u32);
```
"
);
/// The data a scene is entered with.
///
/// ```
/// use thrum::Scene;
/// #[derive(Scene, Default)]
/// struct Play;
/// ```
pub trait SceneType: Data {
    /// Decode an authored scene value.
    ///
    /// ```
    /// use thrum::{Scene, SceneType};
    /// #[derive(Scene, Default)] struct Play;
    /// let _ = Play::__authored("Play").unwrap();
    /// ```
    ///
    /// # Errors
    /// The value has fields that cannot be read or the input is malformed.
    #[doc(hidden)]
    fn __authored(input: &str) -> crate::Result<Self> {
        Err(crate::Error::invalid(
            input,
            "this scene cannot be read from RON",
        ))
    }

    /// The fields an authored value has.
    ///
    /// ```
    /// use thrum::{Scene, SceneType};
    /// #[derive(Scene, Default)] struct Play;
    /// assert!(Play::__fields().is_empty());
    /// ```
    #[doc(hidden)]
    fn __fields() -> Vec<crate::ids::AuthoredField> {
        Vec::new()
    }
}

type VisitId<'a> = dyn FnMut(std::any::TypeId, u128) + 'a;

/// Canonical writer passed to a game-data derive.
/// ```
/// use thrum::{Data, __derive::DataWriter};
/// fn write_points(points: u32, writer: &mut DataWriter<'_, '_>) {
///     points.write(writer);
/// }
/// ```
pub struct DataWriter<'a, 'storage> {
    pub(crate) digest: &'a mut Digest<'storage>,
    content_ids: Option<&'a mut VisitId<'a>>,
    pub(crate) save_tick: Option<SaveTick>,
    /// Leave out every measure, a number with a fraction or an angle, and write who and what alone. This says
    /// what an entity is called.
    pub(crate) who: Option<&'a dyn Fn(crate::Entity) -> u128>,
}

impl<'a, 'storage> DataWriter<'a, 'storage> {
    pub(crate) fn new(digest: &'a mut Digest<'storage>) -> Self {
        Self {
            digest,
            content_ids: None,
            save_tick: None,
            who: None,
        }
    }

    pub(crate) fn visiting_content_ids(
        digest: &'a mut Digest<'storage>,
        visit: &'a mut VisitId<'a>,
    ) -> Self {
        Self {
            digest,
            content_ids: Some(visit),
            save_tick: None,
            who: None,
        }
    }

    pub(crate) fn content_id(&mut self, kind: std::any::TypeId, key: u128) {
        if let Some(visit) = &mut self.content_ids {
            visit(kind, key);
        }
    }
}

/// Canonical reader passed to a game-data derive.
/// ```
/// use thrum::{Data, __derive::{DataReader, InvalidData}};
/// fn read_points(reader: &mut DataReader<'_, '_>) -> Result<u32, InvalidData> {
///     u32::read(reader)
/// }
/// ```
pub struct DataReader<'a, 'storage>(
    pub(crate) &'a mut StateReader<'storage>,
    Option<FieldTrace<'a>>,
    pub(crate) Option<SaveTick>,
);

/// The two quantities needed to convert an absolute deadline into a portable duration.
#[derive(Clone, Copy)]
pub(crate) struct SaveTick {
    pub(crate) number: u64,
    pub(crate) rate: u32,
}

/// The lookups a decoder may ask of the destination. It cannot reach the program.
pub(crate) trait ImageSource: Send + Sync {
    fn retain_for_save(&self) -> Option<std::sync::Arc<dyn ImageSource>>;
    fn has_record(&self, kind: std::any::TypeId, key: u128) -> bool;
    fn asset_name(&self, id: u128) -> Option<&'static str>;
    #[cfg(not(thrum_flat))]
    fn scenery(&self) -> &crate::ids::scenery::SceneryCatalog;
    fn prefabs(&self) -> &crate::ids::prefab::PrefabNames;
}

/// The roster projection used by generated data codecs.
///
/// ```
/// fn update(players: thrum::Players<'_>) {
///     fn read(_: impl thrum::__derive::PlayerSeats) {}
///     read(players);
/// }
/// ```
#[doc(hidden)]
pub trait PlayerSeats: Copy {
    /// Number of seat positions in the roster, including holes.
    ///
    /// ```
    /// fn count(players: thrum::Players<'_>) -> usize {
    ///     thrum::__derive::PlayerSeats::seated(players)
    /// }
    /// ```
    fn seated(self) -> usize;
    /// The current occupant, with its generation.
    ///
    /// ```
    /// fn first(players: thrum::Players<'_>) -> Option<thrum::Player> {
    ///     thrum::__derive::PlayerSeats::player_at(players, 0)
    /// }
    /// ```
    fn player_at(self, seat: usize) -> Option<crate::Player>;
}

struct FieldTrace<'a> {
    content: &'a dyn ImageSource,
    owner: Option<String>,
    fields: Vec<&'static str>,
    issue: Option<String>,
}

pub(crate) struct ImageContext {
    pub(crate) content: std::sync::Arc<dyn ImageSource>,
    pub(crate) record_names: std::collections::BTreeMap<u128, String>,
    pub(crate) map_names: std::collections::BTreeMap<u128, String>,
    pub(crate) offer_types: std::collections::BTreeMap<u128, String>,
    pub(crate) issue: std::sync::OnceLock<String>,
}

/// Every decode owns its catalogs and first diagnostic, including nested or concurrent decodes.
pub(crate) fn record_image_issue(reader: &StateReader<'_>, message: impl Into<String>) {
    if let Some(context) = reader.given::<ImageContext>() {
        context.issue.get_or_init(|| message.into());
    }
}

pub(crate) fn lookup_old_map_name(reader: &StateReader<'_>, key: u128) -> Option<String> {
    reader.given::<ImageContext>()?.map_names.get(&key).cloned()
}

pub(crate) fn lookup_old_offer_type(reader: &StateReader<'_>, schema: u128) -> Option<String> {
    reader
        .given::<ImageContext>()?
        .offer_types
        .get(&schema)
        .cloned()
}

impl<'a, 'storage> DataReader<'a, 'storage> {
    pub(crate) fn new(reader: &'a mut StateReader<'storage>) -> Self {
        Self(reader, None, None)
    }

    pub(crate) fn checking(
        reader: &'a mut StateReader<'storage>,
        content: &'a dyn ImageSource,
    ) -> Self {
        Self::checking_for(reader, content, None)
    }

    pub(crate) fn checking_for(
        reader: &'a mut StateReader<'storage>,
        content: &'a dyn ImageSource,
        owner: Option<String>,
    ) -> Self {
        Self(
            reader,
            Some(FieldTrace {
                content,
                owner,
                fields: Vec::new(),
                issue: None,
            }),
            None,
        )
    }

    pub(crate) fn asset_name(&self, id: u128) -> Option<&'static str> {
        self.content()?.asset_name(id)
    }

    pub(crate) fn content(&self) -> Option<&dyn ImageSource> {
        self.1.as_ref().map(|trace| trace.content).or_else(|| {
            self.0
                .given::<ImageContext>()
                .map(|ctx| ctx.content.as_ref())
        })
    }

    /// Read a named field and retain its path when resolving a saved scene.
    ///
    /// ```
    /// use thrum::__derive::{DataReader, InvalidData};
    /// fn read_count(reader: &mut DataReader<'_, '_>) -> Result<u32, InvalidData> {
    ///     reader.field("count")
    /// }
    /// ```
    ///
    /// # Errors
    /// The field could not be decoded.
    #[doc(hidden)]
    pub fn field<T: Data>(&mut self, name: &'static str) -> Result<T, InvalidData> {
        if let Some(trace) = &mut self.1 {
            trace.fields.push(name);
            let result = T::read(self);
            self.1
                .as_mut()
                .expect("checking retains trace")
                .fields
                .pop();
            result
        } else {
            T::read(self)
        }
    }

    pub(crate) fn issue(&self) -> Option<&str> {
        self.1.as_ref().and_then(|trace| trace.issue.as_deref())
    }

    fn format_field(trace: &FieldTrace<'_>) -> String {
        if trace.fields.is_empty() {
            "value".to_owned()
        } else {
            trace.fields.join(".")
        }
    }

    pub(crate) fn missing(&mut self, kind: &str) -> InvalidData {
        if let Some(trace) = &mut self.1 {
            let field = Self::format_field(trace);
            let message = if let Some(owner) = &trace.owner {
                format!("a {kind} named by {owner} field {field} is gone")
            } else {
                format!("a {kind} named by field {field} is gone")
            };
            record_image_issue(self.0, message.clone());
            trace.issue.get_or_insert(message);
        }
        InvalidData
    }

    pub(crate) fn mismatched_prefab(&mut self, name: &str, now_requires: &str) -> InvalidData {
        if let Some(trace) = &mut self.1 {
            let field = Self::format_field(trace);
            let message = if let Some(owner) = &trace.owner {
                format!(
                    "prefab '{name}' now requires {now_requires}, held by {owner} field {field}"
                )
            } else {
                format!("prefab '{name}' now requires {now_requires}, held by field {field}")
            };
            record_image_issue(self.0, message.clone());
            trace.issue.get_or_insert(message);
        }
        InvalidData
    }

    pub(crate) fn record(&mut self, kind: std::any::TypeId, key: u128) -> Result<(), InvalidData> {
        if self
            .1
            .as_ref()
            .is_some_and(|trace| !trace.content.has_record(kind, key))
        {
            if let Some(name) = self
                .0
                .given::<ImageContext>()
                .and_then(|ctx| ctx.record_names.get(&key).cloned())
            {
                if let Some(trace) = &mut self.1 {
                    let field = Self::format_field(trace);
                    let message = if let Some(owner) = &trace.owner {
                        format!("content record '{name}' is gone, held by {owner} field {field}")
                    } else {
                        format!("content record '{name}' is gone, held by field {field}")
                    };
                    record_image_issue(self.0, message.clone());
                    trace.issue.get_or_insert(message);
                }
                return Err(InvalidData);
            }
            return Err(self.missing("record"));
        }
        Ok(())
    }
}

/// A malformed value encountered by a game-data derive.
/// ```
/// use thrum::__derive::InvalidData;
/// assert_eq!(format!("{InvalidData:?}"), "InvalidData");
/// ```
#[derive(Clone, Copy, Debug)]
pub struct InvalidData;

macro_rules! profile_data {
    ($($ty:ty),+ $(,)?) => {
        $(impl Data for $ty {
            const SCHEMA: &'static str = stringify!($ty);
            const MAX_ENCODED_BYTES: usize = size_of::<Self>();

            fn same_encoding(&self, other: &Self) -> bool {
                self == other
            }

            fn write(&self, writer: &mut DataWriter<'_, '_>) {
                self.encode(writer.digest);
            }

            #[cfg(feature = "dev")]
            fn dev_read(&self) -> crate::ids::FieldValue {
                serde_json::to_value(self).unwrap_or_else(|_| serde_json::Value::String(self.to_string()))
            }

            #[cfg(feature = "dev")]
            fn dev_decode(value: &crate::ids::FieldValue, _: &mut crate::ids::layer::EditNames<'_>) -> crate::Result<Self> {
                crate::ids::value::scalar(&[], value).or_else(|error| {
                    value.as_str().and_then(|value| value.parse::<Self>().ok()).ok_or(error)
                })
            }

            fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
                Self::decode(reader.0).map_err(|_| InvalidData)
            }
        })+
    };
}

profile_data!(u8, u16, u32, u64, u128, i8, i16, i32, i64, i128, bool);

impl crate::Entity {
    /// Write its number, or what a writer that goes by who and what calls it.
    pub(crate) fn write_fields(&self, writer: &mut DataWriter<'_, '_>) {
        let who = writer.who;
        who.map_or(self.0, |who| who(*self)).write(writer);
    }

    pub(crate) fn read_fields(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        Ok(Self(reader.field("0")?))
    }
}

impl Data for () {
    const SCHEMA: &'static str = "()";
    const MAX_ENCODED_BYTES: usize = 0;
    fn same_encoding(&self, (): &Self) -> bool {
        true
    }
    fn write(&self, _: &mut DataWriter<'_, '_>) {}
    #[cfg(feature = "dev")]
    fn dev_decode(
        value: &crate::ids::FieldValue,
        _: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result<Self> {
        if value.is_null() || value.as_str() == Some("()") {
            Ok(())
        } else {
            Err(crate::Error::invalid("dev field", "expected unit"))
        }
    }

    fn read(_: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        Ok(())
    }
}

impl SceneType for () {}

impl<T: Data> Data for Option<T> {
    const __SURFACE_STORAGE: usize = T::__SURFACE_STORAGE;
    const SCHEMA: &'static str = "Option";
    const SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[T::SCHEMA_ID]);
    const SPATIAL: bool = T::SPATIAL;
    const TRACKS_PLAYERS: bool = T::TRACKS_PLAYERS;
    const FORMER_SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[T::FORMER_SCHEMA_ID]);
    const SAVED_ID: u128 = schema_id(Self::SCHEMA, &[T::SAVED_ID]);
    const SAVED_WITH_CONTENT_PATHS: u128 = schema_id(Self::SCHEMA, &[T::SAVED_WITH_CONTENT_PATHS]);
    const MAX_ENCODED_BYTES: usize = 1_usize.saturating_add(T::MAX_ENCODED_BYTES);
    const __INPUT_BYTES: usize = 1_usize.saturating_add(T::__INPUT_BYTES);

    fn __spatial_content(path: &mut Vec<std::any::TypeId>) -> bool {
        T::__spatial_content(path)
    }

    fn same_encoding(&self, other: &Self) -> bool {
        match (self, other) {
            (Some(left), Some(right)) => left.same_encoding(right),
            (None, None) => true,
            _ => false,
        }
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.is_some().write(writer);
        if let Some(value) = self {
            value.write(writer);
        }
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        bool::read(reader)?.then(|| T::read(reader)).transpose()
    }

    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        self.dev_read_in(&crate::ids::layer::LayerNames::default())
    }

    #[cfg(feature = "dev")]
    fn dev_read_in(&self, layers: &crate::ids::layer::LayerNames) -> crate::ids::FieldValue {
        self.as_ref()
            .map_or(serde_json::Value::Null, |value| value.dev_read_in(layers))
    }

    #[cfg(feature = "dev")]
    fn dev_field(
        &self,
        field: &[String],
        layers: &crate::ids::layer::LayerNames,
    ) -> crate::Result<crate::ids::FieldValue> {
        if let Some(value) = self {
            value.dev_field(field, layers)
        } else if field.is_empty() {
            Ok(serde_json::Value::Null)
        } else {
            Err(crate::ids::value::field_missing(field))
        }
    }

    #[cfg(feature = "dev")]
    fn dev_edit(
        &mut self,
        field: &[String],
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result {
        if field.is_empty() {
            if value.is_null() {
                *self = None;
                return Ok(());
            }
            if self.is_none() {
                *self = Self::dev_decode(value, content)?;
                return Ok(());
            }
        }
        self.as_mut()
            .ok_or_else(|| crate::ids::value::field_missing(field))?
            .dev_edit(field, value, content)
    }

    #[cfg(feature = "dev")]
    fn dev_decode(
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result<Self> {
        if value.is_null() {
            Ok(None)
        } else {
            T::dev_decode(value, content).map(Some)
        }
    }

    #[cfg(feature = "dev")]
    fn dev_shape() -> crate::ids::FieldValue {
        match T::dev_shape() {
            serde_json::Value::String(name) => format!("Option<{name}>").into(),
            shape => serde_json::json!({"optional": shape}),
        }
    }

    fn update_players(&mut self, players: impl PlayerSeats, new_tick: bool) {
        if let Some(value) = self {
            value.update_players(players, new_tick);
        }
    }
}

impl<T: Data, const N: usize> Data for [T; N] {
    const __SURFACE_STORAGE: usize = T::__SURFACE_STORAGE.saturating_mul(N);
    const SCHEMA: &'static str = "array";
    const SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[N as u128, T::SCHEMA_ID]);
    const SPATIAL: bool = T::SPATIAL;
    const TRACKS_PLAYERS: bool = T::TRACKS_PLAYERS;
    const FORMER_SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[N as u128, T::FORMER_SCHEMA_ID]);
    const SAVED_ID: u128 = schema_id(Self::SCHEMA, &[N as u128, T::SAVED_ID]);
    const SAVED_WITH_CONTENT_PATHS: u128 =
        schema_id(Self::SCHEMA, &[N as u128, T::SAVED_WITH_CONTENT_PATHS]);
    const MAX_ENCODED_BYTES: usize = N.saturating_mul(T::MAX_ENCODED_BYTES);
    const __INPUT_BYTES: usize = N.saturating_mul(T::__INPUT_BYTES);

    fn __spatial_content(path: &mut Vec<std::any::TypeId>) -> bool {
        T::__spatial_content(path)
    }

    fn same_encoding(&self, other: &Self) -> bool {
        self.iter()
            .zip(other)
            .all(|(left, right)| left.same_encoding(right))
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        for item in self {
            item.write(writer);
        }
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        let mut items = [const { None }; N];
        for item in &mut items {
            *item = Some(T::read(reader)?);
        }
        Ok(items.map(|item| item.expect("all array items decoded")))
    }

    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        self.dev_read_in(&crate::ids::layer::LayerNames::default())
    }

    #[cfg(feature = "dev")]
    fn dev_read_in(&self, layers: &crate::ids::layer::LayerNames) -> crate::ids::FieldValue {
        serde_json::Value::Array(self.iter().map(|value| value.dev_read_in(layers)).collect())
    }

    #[cfg(feature = "dev")]
    fn dev_field(
        &self,
        field: &[String],
        layers: &crate::ids::layer::LayerNames,
    ) -> crate::Result<crate::ids::FieldValue> {
        let Some((index, rest)) = field.split_first() else {
            return Ok(self.dev_read_in(layers));
        };
        index
            .parse::<usize>()
            .ok()
            .and_then(|index| self.get(index))
            .ok_or_else(|| crate::ids::value::field_missing(field))?
            .dev_field(rest, layers)
    }

    #[cfg(feature = "dev")]
    fn dev_edit(
        &mut self,
        field: &[String],
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result {
        let Some((index, rest)) = field.split_first() else {
            *self = Self::dev_decode(value, content)?;
            return Ok(());
        };
        index
            .parse::<usize>()
            .ok()
            .and_then(|index| self.get_mut(index))
            .ok_or_else(|| crate::ids::value::field_missing(field))?
            .dev_edit(rest, value, content)
    }

    #[cfg(feature = "dev")]
    fn dev_decode(
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result<Self> {
        let values = crate::ids::value::array(value, N..=N)?;
        let mut items = [const { None }; N];
        for (item, value) in items.iter_mut().zip(values) {
            *item = Some(T::dev_decode(value, content)?);
        }
        Ok(items.map(|item| item.expect("one value per array item")))
    }

    #[cfg(feature = "dev")]
    fn dev_shape() -> crate::ids::FieldValue {
        crate::ids::value::sequence_shape(T::dev_shape(), "length", N)
    }

    fn update_players(&mut self, players: impl PlayerSeats, new_tick: bool) {
        for value in self {
            value.update_players(players, new_tick);
        }
    }
}

macro_rules! tuple_data {
    ($($($ty:ident $index:tt),+);+ $(;)?) => {$(
        impl<$($ty: Data),+> Data for ($($ty,)+) {
            const __SURFACE_STORAGE: usize = surface_storage::<Self>(&[(
                0_usize $(.saturating_add($ty::__SURFACE_STORAGE))+,
                0_usize $(.saturating_add(size_of::<$ty>().saturating_sub($ty::__SURFACE_STORAGE)))+,
            )]);
            const SCHEMA: &'static str = stringify!(($($ty,)+));
            const SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[$($ty::SCHEMA_ID,)+]);
            const SPATIAL: bool = false $(|| $ty::SPATIAL)+;
            const TRACKS_PLAYERS: bool = false $(|| $ty::TRACKS_PLAYERS)+;
            const FORMER_SCHEMA_ID: u128 = schema_id(Self::SCHEMA, &[$($ty::FORMER_SCHEMA_ID,)+]);
            const SAVED_ID: u128 = schema_id(Self::SCHEMA, &[$($ty::SAVED_ID,)+]);
            const SAVED_WITH_CONTENT_PATHS: u128 = schema_id(Self::SCHEMA, &[$($ty::SAVED_WITH_CONTENT_PATHS,)+]);

            fn __spatial_content(path: &mut Vec<std::any::TypeId>) -> bool {
                false $(|| $ty::__spatial_content(path))+
            }

            fn same_encoding(&self, other: &Self) -> bool {
                true $(&& self.$index.same_encoding(&other.$index))+
            }

            fn write(&self, writer: &mut DataWriter<'_, '_>) {
                $(self.$index.write(writer);)+
            }

            fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
                Ok(($($ty::read(reader)?,)+))
            }

            #[cfg(feature = "dev")]
            fn dev_read(&self) -> crate::ids::FieldValue {
        self.dev_read_in(&crate::ids::layer::LayerNames::default())
    }

    #[cfg(feature = "dev")]
    fn dev_read_in(&self, layers: &crate::ids::layer::LayerNames) -> crate::ids::FieldValue {
                serde_json::Value::Array(vec![$(self.$index.dev_read_in(layers)),+])
            }

            #[cfg(feature = "dev")]
            fn dev_field(&self, field: &[String], layers:&crate::ids::layer::LayerNames) -> crate::Result<crate::ids::FieldValue> {
                match field.split_first() {
                    None => Ok(self.dev_read_in(layers)),
                    $(Some((index, rest)) if index == stringify!($index) => self.$index.dev_field(rest,layers),)+
                    _ => Err(crate::ids::value::field_missing(field)),
                }
            }

            #[cfg(feature = "dev")]
            fn dev_edit(&mut self, field: &[String], value: &crate::ids::FieldValue, content: &mut crate::ids::layer::EditNames<'_>) -> crate::Result {
                match field.split_first() {
                    None => {
                        *self = Self::dev_decode(value, content)?;
                        Ok(())
                    }
                    $(Some((index, rest)) if index == stringify!($index) => self.$index.dev_edit(rest, value, content),)+
                    _ => Err(crate::ids::value::field_missing(field)),
                }
            }

            #[cfg(feature = "dev")]
            fn dev_decode(value: &crate::ids::FieldValue, content: &mut crate::ids::layer::EditNames<'_>) -> crate::Result<Self> {
                let count = [$(stringify!($index)),+].len();
                let values = crate::ids::value::array(value, count..=count)?;
                Ok(($($ty::dev_decode(&values[$index], content)?,)+))
            }

            #[cfg(feature = "dev")]
            fn dev_shape() -> crate::ids::FieldValue {
                serde_json::Value::Array(vec![$($ty::dev_shape()),+])
            }

            fn update_players(&mut self, players: impl PlayerSeats, new_tick: bool) {
                $(self.$index.update_players(players, new_tick);)+
            }
        }
    )+};
}

tuple_data!(
    A 0;
    A 0, B 1;
    A 0, B 1, C 2;
    A 0, B 1, C 2, D 3;
    A 0, B 1, C 2, D 3, E 4;
    A 0, B 1, C 2, D 3, E 4, F 5;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10;
    A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11;
);

#[derive(Clone, Copy)]
pub(crate) struct Stored<T>(pub(crate) T);

impl<T: Data> PartialEq for Stored<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_encoding(&other.0)
    }
}

impl<T: Data> StateEncode for Stored<T> {
    fn encode(&self, digest: &mut Digest<'_>) {
        self.0.write(&mut DataWriter::new(digest));
    }
}

impl<T: Data> StateDecode for Stored<T> {
    fn decode(reader: &mut StateReader<'_>) -> Result<Self, StateDecodeError> {
        let context = reader
            .given::<ImageContext>()
            .map(|ctx| std::sync::Arc::clone(&ctx.content));
        if let Some(content) = context {
            let mut data_reader = DataReader::checking_for(
                reader,
                content.as_ref(),
                Some(format!("component {}", T::SCHEMA)),
            );
            T::read(&mut data_reader)
                .map(Self)
                .map_err(|_| StateDecodeError::Invalid)
        } else {
            T::read(&mut DataReader::new(reader))
                .map(Self)
                .map_err(|_| StateDecodeError::Invalid)
        }
    }
}

/// Data naming one phase of a scene.
///
/// ```
/// #[derive(thrum::Phase)]
/// enum Stage { Play, Finished }
/// ```
pub trait PhaseType: Data {
    /// Every value that needs no fields, which a scene of this type has from the start.
    ///
    /// ```
    /// use thrum::{Phase, PhaseType};
    /// #[derive(Phase)] enum Stage { Rest, Wave(u32) }
    /// assert_eq!(Stage::__plain(), [Stage::Rest]);
    /// ```
    #[doc(hidden)]
    fn __plain() -> Vec<Self> {
        Vec::new()
    }
}

/// Emit reflection adapter methods only when the game enables the dev link.
///
/// ```
/// thrum::__derive::dev_fields! { const DEV_ONLY: bool = true; }
/// ```
#[doc(hidden)]
#[cfg(all(feature = "dev", not(rust_analyzer)))]
#[macro_export]
macro_rules! __thrum_dev_fields { ($($methods:item)*) => { $($methods)* }; }

/// Omit reflection adapter methods when the game disables the dev link.
///
/// ```
/// thrum::__derive::dev_fields! { const DEV_ONLY: bool = true; }
/// ```
#[doc(hidden)]
#[cfg(any(not(feature = "dev"), rust_analyzer))]
#[macro_export]
macro_rules! __thrum_dev_fields {
    ($($methods:item)*) => {};
}
