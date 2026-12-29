//! Stable type and record identities. A field contributes its own identity in declaration order.

/// JSON representation of a named value in a development build.
#[cfg(feature = "dev")]
#[doc(hidden)]
pub type FieldValue = serde_json::Value;

pub(crate) mod model;
#[cfg(not(thrum_flat))]
pub(crate) mod scenery;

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
    pub(crate) fn label(self, rust: &'static str, schema: &'static str) -> &'static str {
        match self {
            Self::Canonical if schema.starts_with("thrum::") => schema,
            _ => rust,
        }
    }

    pub(crate) const fn choose<T: Copy>(self, current: T, original: T) -> T {
        match self {
            Self::Original => original,
            Self::Canonical => current,
        }
    }
}
