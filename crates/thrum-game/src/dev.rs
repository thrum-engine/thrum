//! Development-only reflection and connection support. World edits are retained tick inputs.

pub use crate::ids::action::ActionEdit;
pub(crate) use crate::ids::action::SeatAction;
pub use crate::ids::value::{FieldValue, field_unknown, fields_value, variants_shape};
pub(crate) use crate::ids::value::{
    array, field_missing, names_match, scalar, select_field, sequence_shape, short_type,
};

pub(crate) use crate::observation::profile::{Instant, Profile, RuleTime};

pub(crate) use crate::input::linked::LinkedAction;
pub use thrum_link::costs;
mod edits;
pub(crate) mod late;
#[cfg(thrum_play)]
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios", target_arch = "wasm32")),
    expect(dead_code, reason = "only a game with a picture is pointed at")
)]
pub(crate) mod pointing;
pub(crate) mod seen;
mod wire;
pub(crate) use wire::VERSION;
#[cfg(all(thrum_play, target_os = "macos"))]
pub(crate) use wire::{EngineReply, PendingCodeReload, PixelAsk};

pub(crate) use wire::{
    Address, Connection, CostOperation, CostsAsked, EntityWatch, Envelope, Group, Layers,
    PictureAsk, Pointed, Request, SceneValue,
};

/// The harness or live host owns the open transport across session replacement.
/// No simulation state, recording or worker request can carry a connection.
#[derive(Default)]
pub(crate) struct Tools(Option<Box<Connection>>);
impl Tools {
    pub(crate) fn link(&self) -> Option<&Connection> {
        self.0.as_deref()
    }
    pub(crate) fn link_mut(&mut self) -> &mut Option<Box<Connection>> {
        &mut self.0
    }
}
