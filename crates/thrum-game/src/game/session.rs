//! Who may commit a tick and who reads its emissions. No screen, recorder or
//! network handle is needed to select the owner.

use std::any::TypeId;
#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
use std::collections::HashMap;

#[cfg(all(feature = "dev", feature = "multiplayer"))]
pub(super) mod settings;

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
        #[cfg(any(not(feature = "dev"), target_arch = "wasm32"))]
        drop(fresh);
        match self {
            Self::Solo | Self::Replay => true,
            #[cfg(feature = "multiplayer")]
            Self::MatchHost { .. } | Self::MatchGuest { .. } => true,
            #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
            Self::Trial(tap) => {
                for (kind, count) in fresh {
                    if let Some(total) = tap.counts.get_mut(&kind) {
                        *total += count as u64;
                    }
                }
                tap.reads_inbox
            }
        }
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

/// Speculation carries evidence of what was emitted. It has no facility
/// for storing a checkpoint or running its lazy capture.
#[cfg(feature = "multiplayer")]
struct Guess<E> {
    endpoint: thrum_core::sim::RuntimeEndpoint,
    digest: Option<u64>,
    emissions: E,
}

#[cfg(feature = "multiplayer")]
#[derive(Default)]
pub(super) struct UnconfirmedGuessRing<E>(std::collections::VecDeque<Guess<E>>);

#[cfg(feature = "multiplayer")]
impl<E> UnconfirmedGuessRing<E> {
    /// The first guess follows the last confirmation on the same branch.
    pub(super) fn last_confirmed(&self) -> Option<u64> {
        self.0.front()?.endpoint.tick().checked_sub(1)
    }

    pub(super) fn full(&self) -> bool {
        self.0.len() >= 64
    }

    pub(super) fn remember(
        &mut self,
        endpoint: thrum_core::sim::RuntimeEndpoint,
        digest: Option<u64>,
        emissions: E,
    ) {
        assert!(!self.full());
        debug_assert!(
            self.0
                .back()
                .is_none_or(|last| last.endpoint.tick().checked_add(1) == Some(endpoint.tick()))
        );
        self.0.push_back(Guess {
            endpoint,
            digest,
            emissions,
        });
    }

    pub(super) fn digest(&self, tick: u64) -> Option<u64> {
        self.0
            .front()
            .filter(|first| first.endpoint.tick() == tick)?
            .digest
    }

    pub(super) fn confirm(&mut self, tick: u64) -> Option<(E, Option<u64>)> {
        let guess = self.0.pop_front_if(|first| first.endpoint.tick() == tick)?;
        Some((guess.emissions, guess.digest))
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}
