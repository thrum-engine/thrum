//! Input ownership for a tool holding a control over several pictures.
use crate::ids::action::SeatAction;
/// A virtual device control tied to the player's stay. The screen binding
/// epoch gates a hold or press. For an absolute heading it records whether
/// the request arrived in context, or which epoch last sampled the angle.
pub(crate) struct LinkedAction {
    pub(crate) action: SeatAction,
    pub(crate) player: crate::Player,
    pub(crate) context: Option<crate::InputContext>,
    pub(crate) epoch: Option<u64>,
}
