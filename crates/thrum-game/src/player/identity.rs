//! A seat identity survives changes of roster and input device.
/// One player's stay in a seat. A later occupant receives a new identity.
#[derive(thrum_derive::Data, Copy, Eq, Hash)]
#[thrum_schema("thrum::Player", "player")]
#[thrum_former_private]
#[data(codec = Self)]
///
/// ```
/// assert_eq!(thrum::Player::FIRST.index(), 0);
/// ```
pub struct Player {
    pub(super) seat: u8,
    pub(super) stay: u32,
}
