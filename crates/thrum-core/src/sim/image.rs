//! Portable world-image header, rule identity and validation errors.

use super::component::ComponentSchemaId;
use crate::profile::StateDecodeError;

pub(super) const MAGIC: [u8; 8] = *b"THRWIMG1";
pub(super) const RUNS: [u8; 8] = *b"THRWIMR1";
pub(super) const LENGTH_AT: usize = 40;
pub(super) const HEADER_BYTES: usize = 48;

/// The header selects one wire layout for every column in the image.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Encoding {
    Canonical,
    Runs,
}

/// Target-independent identity derived from the rule set and its build inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuleSetIdentity(pub [u8; 32]);

/// A world image could not be written or installed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorldImageError {
    /// A registered column has no portable codec.
    Schema(ComponentSchemaId),
    /// The image was written under a different rule-set identity.
    RuleSet,
    /// The destination already holds authority state.
    Destination,
    /// The encoding exceeds the destination's byte limit.
    Size,
    /// A field or allocation request failed validation.
    Decode(StateDecodeError),
}

impl std::fmt::Display for WorldImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Schema(schema) => write!(f, "no portable codec for component {}", schema.0),
            Self::RuleSet => f.write_str("world image belongs to another rule set"),
            Self::Destination => f.write_str("world images require a fresh unseeded runtime"),
            Self::Size => f.write_str("world image exceeds its byte limit"),
            Self::Decode(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for WorldImageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Decode(error) => Some(error),
            _ => None,
        }
    }
}

impl From<StateDecodeError> for WorldImageError {
    fn from(error: StateDecodeError) -> Self {
        Self::Decode(error)
    }
}
