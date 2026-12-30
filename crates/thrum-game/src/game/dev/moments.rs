//! What a tool and the person at the screen ask about ticks that were played already.
use serde_json::{Value, json};

use super::Reply;
use crate::{Error, Result, TestGame};

impl TestGame {
    /// Stand at another tick once the window is between two pictures.
    pub(super) fn dev_go(&mut self, id: u64, tick: u64) -> Result<Reply> {
        let unavailable = || {
            Error::invalid(
                "go",
                "it takes a solo game that a tool started, with no other tick on its way",
            )
        };
        if !self.session.services().hosted {
            return Err(unavailable());
        }
        #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
        if let Some(link) = self.tools.link_mut()
            && link.pending_go.is_none()
        {
            link.pending_go = Some((id, tick));
            return Ok(Reply::Defer);
        }
        let _ = (id, tick);
        Err(unavailable())
    }

    /// Tell the person at the screen something.
    pub(super) fn tell_person(&mut self, text: String) -> Value {
        #[cfg(thrum_display)]
        if let Some(link) = self.tools.link_mut() {
            link.pointing.say(text);
        }
        #[cfg(not(thrum_display))]
        drop(text);
        json!({"said": self.session.services().hosted})
    }

    /// Have the tool keep what was just played, up to this tick. The person pressed the key for it.
    #[cfg(thrum_play)]
    pub(in crate::game) fn dev_keep_moment(&mut self) {
        let tick = self.session.world().tick();
        if let Some(link) = self.tools.link_mut() {
            link.send(&json!({"event": "keep_moment", "tick": tick}));
        }
    }
}
