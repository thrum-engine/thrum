//! Whoever watches a play that was sent takes the game over where it ends.
use super::input::DeviceEvent;
use crate::TestGame;
use thrum_app::PointerEvent;
use thrum_render::runtime::FrameError;

pub(super) const ENDS: &str =
    "The play that was sent ends here. Press any key, button or finger to play on from it.";

/// Any key, button or finger plays on from the end. It is not a press of the game's own.
pub(super) fn takes(game: &mut TestGame, event: &DeviceEvent) -> Result<bool, FrameError> {
    let press = match event {
        DeviceEvent::Key(_, pressed) => *pressed,
        DeviceEvent::Pointer(PointerEvent::Button(_, pressed)) => *pressed,
        #[cfg(thrum_ui)]
        DeviceEvent::Interface(event) => {
            matches!(event, thrum_ui::Event::Press { .. })
        }
        _ => false,
    };
    let takes = press && game.watched_to_the_end();
    if takes {
        game.play_on()
            .map_err(|error| FrameError::World(error.to_string()))?;
    }
    Ok(takes)
}
