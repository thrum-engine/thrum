//! Fallible identity inputs. The error can name the project and take even when another input failed.

use thrum_core::sim::RuleSetIdentity;

use super::{ProjectId, hex_encode};
use crate::ReviewError;

impl ProjectId {
    /// Mint a fresh 128-bit random project identifier encoded as 32 lowercase hex digits.
    ///
    /// # Errors
    /// Returns [`ReviewError::Entropy`] if platform randomness fails.
    pub fn generate() -> Result<Self, ReviewError> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|err| ReviewError::Entropy(err.to_string()))?;
        Ok(Self(hex_encode(&bytes)))
    }

    /// Validate and wrap an existing opaque project identifier.
    ///
    /// Identifiers must be 8 to 64 ASCII alphanumeric, `-` or `_` characters with no whitespace or
    /// path separators.
    ///
    /// # Errors
    /// Returns [`ReviewError::InvalidData`] if the identifier is malformed.
    pub fn parse(text: &str) -> Result<Self, ReviewError> {
        if !(8..=64).contains(&text.len())
            || !text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(ReviewError::invalid(
                "project_id",
                "project identifier must be 8..=64 ASCII alphanumeric, '-' or '_' characters",
            ));
        }
        Ok(Self(text.to_owned()))
    }
}

/// Parse a 64-character lowercase hexadecimal string into a [`RuleSetIdentity`].
///
/// # Errors
/// Returns [`ReviewError::InvalidData`] if `text` is not 64 lowercase hexadecimal digits.
pub fn rule_set_from_hex(text: &str) -> Result<RuleSetIdentity, ReviewError> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return Err(ReviewError::invalid(
            "rule_set_identity",
            "expected 64 lowercase hexadecimal digits",
        ));
    }
    let mut out = [0u8; 32];
    for (index, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = nibble(pair[0]).ok_or_else(|| {
            ReviewError::invalid(
                "rule_set_identity",
                "non-hex character in rule-set identity",
            )
        })?;
        let lo = nibble(pair[1]).ok_or_else(|| {
            ReviewError::invalid(
                "rule_set_identity",
                "non-hex character in rule-set identity",
            )
        })?;
        out[index] = (hi << 4) | lo;
    }
    Ok(RuleSetIdentity(out))
}

const fn nibble(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}
