//! Browser shell shared by Thrum games (wasm32 only).
//!
//! [`WebShell`] owns a game's prepared [`RenderWorld`](thrum_render::runtime::RenderWorld) together with the WebGPU canvas surface,
//! its device, the device-loss signal and detached device replacement. [`PageGame`] exposes the
//! ordinary game through an engine-owned wasm interface. The shared page driver forwards animation,
//! input and visibility events. Explicit capture drivers can supply timestamps directly. A game keeps its report text, controls and authored scene, reading typed
//! counters from [`WebShell::status`] and [`WebShell::samples`].
//!
//! Loss policy: once loss is observed, no call reaches the lost device. Frames only advance
//! authority; edits through [`WebShell::world_mut`] and [`WebShell::source_mut`] (CPU state)
//! stay allowed and the replacement draws them; capture is refused; a scene contribution
//! attached while lost is held and attached right after the replacement is published.

mod admission;
mod controls;
mod device;
mod page;
mod page_exports;
mod pipelines;
mod recovery;
mod shell;
mod store;

#[cfg(feature = "interface")]
use crate::GameError;

pub use crate::web_profile_choice::DeviceProfiles;
pub use admission::ProfileIntake;
pub use controls::ControlBinding;
pub use device::{DeviceOptions, WebHostError};
pub use page::{ControlTiming, PageGame, PageRuntime, parameter_json};
pub use shell::{
    SAMPLES, WebFrameCost, WebShell, WebStatus, create_game, create_game_with_feature_mask,
    create_game_with_options,
};
pub use store::{LiveStore, read_exported_store, read_page_store};

/// Translate a canvas contact to a first-chance interface event.
///
/// # Errors
/// Refuses an unknown pointer source or phase, or an out-of-range mouse button.
#[cfg(feature = "interface")]
pub fn interface_pointer(
    source: &str,
    phase: &str,
    id: u32,
    point: [f64; 2],
) -> Result<thrum_ui::Event<crate::KeyCode>, GameError> {
    use thrum_ui::{Contact, Event};
    let contact = match source {
        "mouse" => Contact::Pointer(
            u16::try_from(id).map_err(|error| GameError::Rejected(error.to_string()))?,
        ),
        "touch" | "pen" => Contact::Touch(u64::from(id)),
        _ => {
            return Err(GameError::Rejected(
                "unknown interface pointer source".into(),
            ));
        }
    };
    Ok(match phase {
        "down" => Event::Press {
            contact,
            position: Some(point),
            intent: None,
        },
        "up" => Event::Release(contact, Some(point)),
        "move" => Event::Move(contact, point),
        "hover" => Event::Hover(point),
        "cancel" => Event::Cancel(contact),
        _ => {
            return Err(GameError::Rejected(
                "unknown interface pointer phase".into(),
            ));
        }
    })
}
