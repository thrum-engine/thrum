//! Results and recovery decisions shared by the independent storage backends.

use crate::definition::save::SlotBytes;

/// Why what a file holds is kept beside what is written next.
#[derive(Clone, Copy)]
pub(crate) enum Aside {
    /// The game can't read it.
    Unreadable,
    /// It is from later ticks of a play that went back and on another way.
    #[cfg(feature = "dev")]
    Later,
}

impl Aside {
    /// The word its other name has.
    pub(super) const fn word(self) -> &'static str {
        match self {
            Self::Unreadable => "unreadable",
            #[cfg(feature = "dev")]
            Self::Later => "later",
        }
    }
}

/// A failed write may follow a successful publication the game has not observed yet.
pub(crate) struct WriteFailure {
    pub(crate) reason: String,
    pub(crate) published: Option<SlotBytes>,
}
