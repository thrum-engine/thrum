//! Mark worker output so the caller can separate it from a game's own messages.

use crate::Error;
use std::io::{self, Write as _};
use thrum_playtest::protocol::MARK;

/// Write one marked line. What the game printed before it may have left a line open.
pub(super) fn say(value: &impl serde::Serialize) {
    if let Ok(json) = serde_json::to_string(value) {
        let mut out = io::stdout().lock();
        let _told = out.write_all(format!("\n{MARK}{json}\n").as_bytes());
        let _sent = out.flush();
    }
}

pub(super) fn unread(why: &serde_json::Error) -> Error {
    Error::invalid("playtest worker", why.to_string())
}
