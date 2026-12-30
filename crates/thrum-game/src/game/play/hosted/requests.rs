//! Answer tool requests against the current frame. The draw takes place
//! only when its assets and overlay are ready.
use super::{loading::Loading, overlay::Overlay, report::DevFrames, scene_state::SceneState};
use crate::TestGame;
use thrum_render::runtime::FrameError;

/// Send the picture that is ready, answer what can be answered now, and note the picture that is
/// asked for next.
pub(super) fn hear(
    frames: &DevFrames,
    overlay: Option<&Overlay>,
    loading: Option<&SceneState<Loading>>,
    game: &mut TestGame,
) -> Result<(), FrameError> {
    let mut pictures = frames.pictures();
    if let Some((id, reply)) = pictures.take_reply() {
        game.publish_dev_picture(id, reply);
    }
    game.__dev_pump();
    game.cut_after_unseen_ticks()
        .map_err(|error| FrameError::World(error.to_string()))?;
    // The picture is taken of the first frame that draws what it should show.
    let drawn = overlay
        .map_or(Ok(true), |overlay| overlay.begin(game))
        .map_err(|error| FrameError::World(error.to_string()))?;
    let missing = loading.map(SceneState::borrow_mut);
    let missing = missing.filter(|loading| loading.waits());
    let link = game.tools.link().filter(|_| drawn);
    let request = link.and_then(|link| {
        // The frame after this one is the one that is taken.
        if link.settling > 2 || link.walking && link.picture_steps > 2 {
            return None;
        }
        // The frame of a new mark is where the last picture had the thing.
        if link.pointing.unplaced() {
            return None;
        }
        link.picture
    });
    pictures.ask(request, missing.map(|loading| loading.missing()));
    if pictures.request.is_none() {
        pictures.endpoints.clear();
    }
    // With the picture itself, whose frame may be the next to be drawn.
    if let Some(link) = game.tools.link_mut() {
        frames.costs().hear(&mut link.costs);
    }
    Ok(())
}
