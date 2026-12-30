//! Stable type and record identities. A field contributes its own identity in declaration order.

/// JSON representation of a named value in a development build.
#[cfg(feature = "dev")]
#[doc(hidden)]
pub type FieldValue = serde_json::Value;

#[cfg(feature = "dev")]
pub(crate) mod action;
pub(crate) mod content;
pub(crate) mod hash;
#[cfg(feature = "dev")]
pub(crate) mod layer;
pub(crate) mod location;
pub(crate) mod model;
pub(crate) mod prefab;
#[cfg(not(thrum_flat))]
pub(crate) mod scenery;
#[cfg(feature = "dev")]
pub(crate) mod tuning;
#[cfg(feature = "dev")]
pub(crate) mod value;

const SCHEMA_SEED: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;

/// Compose a portable schema fingerprint from a declaration and its field schemas.
/// ```
/// use thrum::{Data, __derive::schema_id};
/// assert_ne!(schema_id("Score", &[u32::SCHEMA_ID]), schema_id("Score", &[u64::SCHEMA_ID]));
/// ```
pub const fn schema_id(declaration: &str, fields: &[u128]) -> u128 {
    let (engine, declaration) = crate::names::reached(declaration);
    let mut hash = schema_hash(schema_hash(SCHEMA_SEED, engine), declaration);
    let mut index = 0;
    while index < fields.len() {
        hash = schema_hash(hash, &fields[index].to_le_bytes());
        index += 1;
    }
    hash
}

pub(crate) const fn schema_hash(mut hash: u128, bytes: &[u8]) -> u128 {
    let mut index = 0;
    while index < bytes.len() {
        hash =
            (hash ^ bytes[index] as u128).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
        index += 1;
    }
    hash
}

/// Selected once when loading a recording or a code handoff. A fresh world
/// always uses the canonical epoch. The tag is outside the state byte stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Epoch {
    #[serde(rename = "1")]
    Original,
    #[default]
    #[serde(rename = "2")]
    Canonical,
}

impl Epoch {
    pub(crate) const fn original() -> Self {
        Self::Original
    }

    /// Diagnostic names in a handoff are compared across rebuilds too.
    pub(crate) fn label(self, rust: &str, schema: &str) -> String {
        match self {
            Self::Canonical if schema.starts_with("thrum::") => schema.to_owned(),
            _ => crate::names::presented(rust).into_owned(),
        }
    }

    pub(crate) const fn choose<T: Copy>(self, current: T, original: T) -> T {
        match self {
            Self::Original => original,
            Self::Canonical => current,
        }
    }
}

/// The link between an in-world camera and the surfaces showing its picture.
/// Equal names work across saves, replays and a new build of a game.
///
/// ```
/// use thrum::ViewName;
/// const DECK: ViewName = ViewName::new("deck");
/// assert_ne!(DECK, DECK.nth(1));
/// ```
#[derive(crate::Data, Copy, Eq, PartialOrd, Ord, Hash)]
#[thrum_schema("thrum::ViewName", "ids")]
pub struct ViewName {
    label: [u8; 32],
    index: u32,
}

impl ViewName {
    /// Name the first camera in a set. Names are case sensitive.
    ///
    /// # Panics
    /// The name is empty, contains a zero byte or exceeds 32 UTF-8 bytes.
    ///
    /// ```
    /// let gate = thrum::ViewName::new("gate");
    /// assert_eq!(gate.to_string(), "gate");
    /// ```
    #[must_use]
    pub const fn new(label: &str) -> Self {
        let bytes = label.as_bytes();
        assert!(
            !bytes.is_empty() && bytes.len() <= 32,
            "a view name needs 1 to 32 bytes"
        );
        let mut name = Self {
            label: [0; 32],
            index: 0,
        };
        let mut at = 0;
        while at < bytes.len() {
            assert!(bytes[at] != 0, "a view name contains a zero byte");
            name.label[at] = bytes[at];
            at += 1;
        }
        name
    }

    /// Give each car its own rear camera, starting at zero.
    ///
    /// ```
    /// const REAR: thrum::ViewName = thrum::ViewName::new("rear");
    /// assert_eq!(REAR.nth(0), REAR);
    /// ```
    #[must_use]
    pub const fn nth(mut self, index: u32) -> Self {
        self.index = index;
        self
    }
}

impl std::fmt::Display for ViewName {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self
            .label
            .iter()
            .position(|v| *v == 0)
            .unwrap_or(self.label.len());
        out.write_str(std::str::from_utf8(&self.label[..n]).unwrap_or("?"))?;
        if self.index != 0 {
            write!(out, "[{}]", self.index)?;
        }
        Ok(())
    }
}

/// One field of a scene, as somebody who names the scene has to write it.
///
/// ```
/// use thrum::{Scene, SceneType};
/// #[derive(Scene, Default)] struct Ended { score: u32 }
/// assert_eq!(Ended::__fields()[0].kind, "u32");
/// ```
#[doc(hidden)]
#[derive(Debug)]
pub struct AuthoredField {
    /// Its name, or none in a tuple.
    ///
    /// ```
    /// fn name(field: &thrum::__derive::AuthoredField) -> Option<&str> { field.name }
    /// ```
    pub name: Option<&'static str>,
    /// Its type, as the game's Rust writes it.
    ///
    /// ```
    /// fn kind(field: &thrum::__derive::AuthoredField) -> &str { field.kind }
    /// ```
    pub kind: &'static str,
    /// A value of it, where any value can be shown.
    ///
    /// ```
    /// fn value(field: &thrum::__derive::AuthoredField) -> Option<&str> { field.sample.as_deref() }
    /// ```
    pub sample: Option<String>,
    /// Whether it may be left out.
    ///
    /// ```
    /// fn optional(field: &thrum::__derive::AuthoredField) -> bool { field.optional }
    /// ```
    pub optional: bool,
}

impl AuthoredField {
    /// It may be left out as well where the scene itself has a default.
    ///
    /// ```
    /// use thrum::__derive::{ReadSceneField, SceneField};
    /// let field = (&&SceneField::<thrum::Side>::default()).describe(Some("side"), "Side");
    /// assert!(!field.optional && field.or(true).optional);
    /// ```
    #[must_use]
    pub fn or(self, scene_has_a_default: bool) -> Self {
        Self {
            optional: self.optional || scene_has_a_default,
            ..self
        }
    }
}

/// Live handles in entity order for a loan at a rule barrier.
pub(crate) type LiveDirectory = std::sync::Arc<Vec<(crate::Entity, thrum_core::Handle)>>;
