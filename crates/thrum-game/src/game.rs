//! Runtime owners. The public builder and test handle assemble them in host.
use std::num::NonZeroUsize;

const DEFAULT_HISTORY: NonZeroUsize = NonZeroUsize::new(512).expect("positive history");

mod assets;
pub(crate) mod definition;
#[cfg(not(thrum_flat))]
pub(crate) mod figures;
pub(crate) mod host;
mod seat;
mod session;
#[cfg(test)]
mod session_tests;
#[doc(hidden)]
#[cfg(not(target_arch = "wasm32"))]
pub use assets::__verify_cooked_music;
#[cfg(all(test, not(thrum_flat)))]
mod camera3d {
    mod tests;
}
mod crew;
#[cfg(feature = "dev")]
pub(crate) mod dev;
#[cfg(all(
    feature = "dev",
    thrum_play,
    any(target_os = "macos", target_arch = "wasm32")
))]
pub(crate) use crate::observation::stopped::refusal;
#[cfg(test)]
mod event_tests;
mod input;
#[cfg(test)]
mod labels;
#[cfg(feature = "multiplayer")]
pub(crate) mod multiplayer;
#[cfg(test)]
mod wheel_tests;
#[cfg(feature = "multiplayer")]
pub use multiplayer::{Invite, Lobby, Multiplayer, Pausing, Session, SessionState};
mod queries;
pub use queries::{BotTurn, StepReport};
pub(crate) mod recording;
pub use recording::Recording;
#[cfg(all(
    thrum_play,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32"),
    not(thrum_flat)
))]
pub(crate) mod adapters;
#[cfg(thrum_play)]
pub(crate) mod play;
#[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
pub(crate) use play::web::dev_string;
pub(crate) mod observation;
pub(crate) mod reload;
pub(crate) mod restart;
#[cfg(test)]
mod rope_tests;
mod rules_module;
pub(crate) mod save;
pub(crate) mod screen;
pub(crate) mod seating;
pub use input::{Steering, TestPlayer};
pub use seating::LocalPlayers;

#[cfg(test)]
mod tests;
