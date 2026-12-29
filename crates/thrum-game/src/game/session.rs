//! Who may commit a tick and who reads its emissions. No screen, recorder or
//! network handle is needed to select the owner.

use std::any::TypeId;
#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
use std::collections::HashMap;

pub(super) enum SessionMode {
    Solo,
    Replay,
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    Trial(EventCounterTap),
    #[cfg(feature = "multiplayer")]
    MatchHost {
        listen: bool,
    },
    #[cfg(feature = "multiplayer")]
    MatchGuest {
        windowed_host: bool,
    },
}

impl SessionMode {
    /// Count fresh emissions as they leave the world, before any inbox is
    /// drained. A trial with nobody to read payloads never owns their bytes.
    pub(super) fn deliver(&mut self, fresh: impl Iterator<Item = (TypeId, usize)>) -> bool {
        #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
        if let Self::Trial(tap) = self {
            for (kind, count) in fresh {
                if let Some(total) = tap.counts.get_mut(&kind) {
                    *total += count as u64;
                }
            }
            return tap.reads_inbox;
        }
        #[cfg(any(not(feature = "dev"), target_arch = "wasm32"))]
        drop(fresh);
        true
    }

    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(super) fn trial(kinds: impl Iterator<Item = TypeId>, reads_inbox: bool) -> Self {
        Self::Trial(EventCounterTap {
            counts: kinds.map(|kind| (kind, 0)).collect(),
            reads_inbox,
        })
    }

    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(super) fn count(&self, kind: TypeId) -> u64 {
        let Self::Trial(tap) = self else {
            unreachable!("only a trial has event measures")
        };
        tap.counts[&kind]
    }
}

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
pub(super) struct EventCounterTap {
    counts: HashMap<TypeId, u64>,
    reads_inbox: bool,
}
