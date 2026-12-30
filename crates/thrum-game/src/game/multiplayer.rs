//! Statements of a connection and its inputs. The host drives the session.
pub(in crate::game) mod closing;
pub(super) mod connection;
#[cfg(any(thrum_play, test))]
pub(super) mod courier;
pub(crate) mod lobby;
pub(crate) mod prediction;
pub(crate) mod screen;
pub(crate) mod service;
pub(super) use crate::player::MatchScreen;
pub use lobby::Lobby;
pub use screen::{Session, SessionState};
pub use service::Invite;

pub(crate) use super::definition::match_rules::prediction_ticks;
pub use super::definition::match_rules::{Multiplayer, Pausing};
