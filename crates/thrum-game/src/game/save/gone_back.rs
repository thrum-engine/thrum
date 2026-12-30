//! The slots of a game that was sent back to a tick it played already. While it goes over the same
//! ticks again its slots keep what they hold, which is from later. Once it plays on another way it
//! saves as ever, and what came later stays beside the new slot.
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct GoneBack {
    /// The last tick that was gone over again, until one is played another way.
    over: Option<u64>,
    /// Slots that hold what a later tick saved of a play that was left.
    later: BTreeSet<String>,
}

impl GoneBack {
    /// Take over from the game that ran before in the same play.
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) fn follow(&mut self, from: &mut Self) {
        self.later.append(&mut from.later);
    }
}

impl GoneBack {
    pub(super) fn visit(&mut self, tick: u64) {
        self.over = Some(tick);
    }
    pub(super) const fn replaying(&self) -> bool {
        self.over.is_some()
    }

    // A replay always observes the committed part of a write or the pending
    // tick. The slot owner supplies both without giving up the file handles.
    pub(super) fn later<'a>(
        &self,
        receipts: impl Iterator<Item = (&'a String, Option<u64>)>,
    ) -> BTreeSet<String> {
        let mut later = self.later.clone();
        if let Some(over) = self.over {
            later.extend(
                receipts
                    .filter_map(|(slot, at)| at.filter(|tick| *tick > over).map(|_| slot.clone())),
            );
        }
        later
    }

    pub(super) fn branch(&mut self, later: BTreeSet<String>) {
        self.later = later;
        self.over = None;
    }
    pub(super) fn carry(&mut self, later: BTreeSet<String>) {
        self.later = later;
    }
    pub(super) fn take(&mut self, name: &str) -> bool {
        self.later.remove(name)
    }
}
