//! Caller-clocked deterministic matches over the message link.

mod client;
mod clock;
mod host;
mod prediction;
mod protocol;
mod wire;

pub use client::{Client, ClientState, Controls};
pub use clock::{Playout, Skip, Stall};
pub use host::{Host, HostState, PeerDisconnect, PeerStream};
pub use prediction::{
    ControllerInput, ControllerView, Correction, CorrectionCause, NoPrediction,
    PredictedController, PredictionEvent,
};

pub use protocol::{
    Close, DigestPart, Disposition, Divergence, EndReason, Input, PROTOCOL, PlayedAhead,
    PlayerToken, Refusal, ResultEvent, Roster, RosterEvents, SLOTS, SessionError, Settings, World,
};
pub use wire::{INPUT_BATCH_BYTES, LOCAL_ACTION_BYTES};
