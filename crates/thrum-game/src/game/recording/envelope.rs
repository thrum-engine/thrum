//! The envelope accepted by a recording reader, before the game opens a session.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
pub(in crate::game) const FILE_LIMIT: u64 = 128 * 1024 * 1024;
/// How a packed file begins, as `gzip` writes one that holds nothing but its bytes.
const PACKED: [u8; 4] = [0x1f, 0x8b, 8, 0];
const HEADER: usize = 10;
/// A checksum and the length of what is packed.
const TRAILER: usize = 8;

/// Who a recorded play is shown to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::game) enum Audience {
    /// Whoever works on the game. It stands where the play ends.
    Maker,
    /// Whoever it was sent to. They go on from where it ends.
    Receiver,
}

/// What a sent recording says beside its input.
#[derive(Clone, Serialize, Deserialize)]
pub(in crate::game) struct Sent {
    /// The package of the game it is a play of.
    pub(super) game: String,
    /// The moment it was sent for, as the tools that sent it tell it to those that open it.
    pub(super) moment: serde_json::Value,
}

/// The bytes of a recording, out of a packed file or as they are.
pub(super) fn unpacked(bytes: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>> {
    if !bytes.starts_with(&PACKED) {
        return Ok(bytes.into());
    }
    let damaged = || {
        let why = "the file is damaged or only a part of it arrived";
        Error::refused("T0401", "sent play", why, "Have it sent again.")
    };
    let number = |bytes: &[u8]| bytes.last_chunk().copied().map(u32::from_le_bytes);
    let length = number(bytes).ok_or_else(damaged)? as usize;
    let body = bytes.len().checked_sub(TRAILER);
    let body = body.and_then(|end| bytes.get(HEADER..end));
    let body = body.ok_or_else(damaged)?;
    // Nothing longer is ever sent, so the end of this file is not its own.
    if length as u64 > FILE_LIMIT {
        return Err(damaged());
    }
    #[cfg(feature = "packed")]
    {
        let whole = miniz_oxide::inflate::decompress_to_vec_with_limit(body, length);
        let sum = number(&bytes[..bytes.len() - 4]);
        let whole = whole
            .ok()
            .filter(|whole| whole.len() == length && Some(checksum(whole)) == sum);
        whole.map(Into::into).ok_or_else(damaged)
    }
    #[cfg(not(feature = "packed"))]
    {
        let _ = body;
        let why = "it is packed, and this build of the engine can't unpack it";
        Err(Error::invalid("recording", why))
    }
}

/// The checksum that `gzip` writes of what it packed.
#[cfg(feature = "packed")]
pub(super) fn checksum(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| {
            (sum >> 1) ^ (0xedb8_8320 & (sum & 1).wrapping_neg())
        })
    })
}
