use crate::settings::{Local, Shared};

/// What a game's screen offers its player to change, borrowed for one picture.
#[derive(Clone, Copy)]
pub(crate) struct Offered<'a> {
    pub(crate) local: &'a [Local],
    pub(crate) shared: &'a [Shared],
    /// Whether this screen may change the options of the world: always alone, and in a match the
    /// host's.
    pub(crate) world_is_theirs: bool,
}
