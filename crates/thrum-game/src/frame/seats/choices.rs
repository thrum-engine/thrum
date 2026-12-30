use crate::{PadId, Player, game::seating::Seating};
use std::cell::{Cell, RefCell};

/// What a frame function asked of the seats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    Join(PadId),
    Leave(Player),
}

/// The seats at this machine and what this picture's frame functions said about them.
#[derive(Default)]
pub(crate) struct Seats {
    pub(crate) seating: Seating,
    pub(crate) wishes: RefCell<Vec<Wish>>,
    /// A frame function of this picture asks for itself, so no card does.
    pub(crate) own: Cell<bool>,
    /// The events are a recording's, and those of the person in this place.
    pub(crate) replayed: Option<usize>,
}
