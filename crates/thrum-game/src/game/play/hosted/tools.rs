//! What the host does for the tools that are attached: it hears them between pictures, and says
//! when it owes them another one.

#[cfg(target_os = "macos")]
use std::time::Duration;

#[cfg(target_os = "macos")]
use thrum_render::runtime::FrameError;

#[cfg(any(target_os = "macos", target_arch = "wasm32"))]
use super::World;
use super::{TestGame, requests::hear};

#[cfg(any(target_os = "macos", target_arch = "wasm32"))]
impl World {
    pub(super) fn publish_picture(&self, game: &mut TestGame) {
        if let Some(frames) = &self.dev_frames
            && let Some((id, reply)) = frames.pictures().take_reply()
        {
            game.publish_dev_picture(id, reply);
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl World {
    /// Hand the page what is ready to send, and answer at once each request it brought that needs
    /// no frame.
    pub(in crate::game::play) fn exchange_dev(&self, input: &str) -> String {
        let mut game = self.game.borrow_mut();
        self.publish_picture(&mut game);
        let Some(link) = game.tools.link_mut() else {
            return String::new();
        };
        link.browser_receive(input);
        if !input.is_empty()
            && let Some(frames) = &self.dev_frames
        {
            // The request that failed waits still, and stops the next frame, which says why.
            drop(hear(
                frames,
                self.overlay.as_ref(),
                self.loading.as_ref(),
                &mut game,
            ));
        }
        let link = game.tools.link_mut().as_mut();
        link.map_or_default(|link| link.browser_send())
    }
}

#[cfg(target_os = "macos")]
impl World {
    pub(in crate::game::play) fn dev_attached(&self) -> bool {
        self.game.borrow_mut().tools.link().is_some()
    }

    /// How large the tools want the pictures.
    pub(in crate::game::play) fn wished_extent(&self) -> Option<[u32; 2]> {
        let game = self.game.borrow_mut();
        game.tools.link()?.offscreen_extent
    }

    /// Send the picture that is ready.
    pub(in crate::game::play) fn send_picture(&self) {
        self.publish_picture(&mut self.game.borrow_mut());
    }

    /// Wait at most `interval` for a request, and answer it if it needs no frame. Returns whether
    /// one came.
    pub(in crate::game::play) fn hear_tools(&self, interval: Duration) -> Result<bool, FrameError> {
        let mut game = self.game.borrow_mut();
        let Some(link) = game.tools.link() else {
            return Ok(false);
        };
        let heard = link
            .wait_for_input(interval)
            .map_err(|error| FrameError::World(error.to_string()))?;
        if heard && let Some(frames) = &self.dev_frames {
            hear(
                frames,
                self.overlay.as_ref(),
                self.loading.as_ref(),
                &mut game,
            )?;
        }
        Ok(heard)
    }

    /// Whether a tool's request waits for a frame, though the clock stands.
    pub(in crate::game::play) fn tool_waits(&self) -> bool {
        let game = self.game.borrow_mut();
        let link = game.tools.link();
        link.is_some_and(crate::dev::Connection::waits_for_a_frame)
    }

    /// Whether another thread still works for a tool, whose answer the next frames give.
    pub(in crate::game::play) fn tool_works(&self) -> bool {
        let game = self.game.borrow_mut();
        game.tools
            .link()
            .is_some_and(crate::dev::Connection::engine_worker_busy)
    }

    /// Whether the next frame only builds a picture up, so that it can be prepared while the graphics
    /// chip still draws the last one.
    pub(in crate::game::play) fn builds_up(&self) -> bool {
        let game = self.game.borrow_mut();
        let link = game.tools.link();
        link.is_some_and(crate::dev::Connection::still_builds_up)
    }

    /// The pixel an agent asked about since the last look.
    pub(in crate::game::play) fn asked_pixel(&self) -> Option<super::pixel::AskedPixel> {
        super::pixel::AskedPixel::of(&self.game)
    }
}
