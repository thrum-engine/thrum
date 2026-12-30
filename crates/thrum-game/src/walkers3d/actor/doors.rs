//! How a walker handles doors and which locked doors it remembers.
use crate::{Entity, Seconds};

pub(in crate::walkers3d) mod gate;

/// How many of those he goes by at once.
const TRIES: usize = 8;

/// What somebody does with a shut door.
#[derive(crate::Data, Copy, Eq)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::walkers3d::Does", "walkers3d::doors")]
pub(super) enum Does {
    Opens,
    Forces,
    /// He goes through as if none were there.
    Passes,
    /// It is a wall to him.
    Leaves,
}

/// How a walker is with doors, and the one he has to do with.
#[derive(crate::Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::walkers3d::Hand", "walkers3d::doors")]
pub(super) struct Hand {
    does: Does,
    /// How long he stands at a door before it opens.
    pause: Seconds,
    unlocks: bool,
    shuts: bool,
    /// The door he stands at, and for how long he has.
    at: Option<Entity>,
    stood: Seconds,
    /// The one he goes through and shuts after him.
    behind: Option<Entity>,
    /// Those he found shut for good, and until when he goes by that.
    tried: [Option<(Entity, u64)>; TRIES],
}

impl Hand {
    pub(super) const NEW: Self = Self {
        does: Does::Opens,
        pause: Seconds::lit(0.4),
        unlocks: false,
        shuts: false,
        at: None,
        stood: Seconds::ZERO,
        behind: None,
        tried: [None; TRIES],
    };

    pub(super) fn passes(&self) -> bool {
        self.does == Does::Passes
    }

    /// The door he stands at, and for how long he has.
    #[cfg(feature = "dev")]
    pub(super) const fn at(&self) -> Option<(Entity, Seconds)> {
        match self.at {
            Some(door) => Some((door, self.stood)),
            None => None,
        }
    }

    /// The doors he found shut and goes round.
    #[cfg(feature = "dev")]
    pub(super) fn tried(&self) -> impl Iterator<Item = Entity> {
        self.tried.iter().flatten().map(|(door, _)| *door)
    }
}
