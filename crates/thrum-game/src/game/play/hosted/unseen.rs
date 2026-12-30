//! A run that nobody sees: the game's clock, its input and the frame functions of its pictures, with
//! no graphics chip. What a player would have heard is made as in a window, in a few seconds for a
//! minute of play.

use std::{path::Path, time::Duration};

use thrum_render::runtime::{FrameError, FrameWorld as _};

use super::World;

/// A game that plays without being drawn.
pub(in crate::game::play) struct Unseen {
    pub(super) world: World,
    /// The screen's clock at the last picture.
    clock: Duration,
    extent: [u32; 2],
}

impl Unseen {
    pub(super) const fn new(world: World, extent: [u32; 2]) -> Self {
        Self {
            world,
            clock: Duration::ZERO,
            extent,
        }
    }

    /// Come to this moment of the screen's clock, and do all that a picture does but draw it.
    #[expect(clippy::cast_precision_loss, reason = "picture dimensions fit a float")]
    pub(in crate::game::play) fn picture(&mut self, now: Duration) -> Result<(), FrameError> {
        self.world.advance(now)?;
        let alpha = self.world.presentation_alpha_at(Duration::ZERO);
        let dt = now.saturating_sub(self.clock).as_secs_f32();
        self.clock = now;
        let mut game = self.world.game.borrow_mut();
        let extent = self.extent.map(|axis| axis as f32);
        game.draw_sample(dt, Some(alpha), Some(extent))
            .map_err(|error| FrameError::Scene(error.to_string()))?;
        #[cfg(thrum_ui)]
        if let Some(interface) = &self.world.interface {
            // What the player's keys and mouse reach is where it was laid out.
            let mut interface = interface.borrow_mut();
            game.screens
                .active()
                .primary()
                .size_interface(&mut interface);
            let draft = game.screens.active().primary().interface.borrow();
            drop(interface.paint(self.extent, &draft.draft, None, |_| {}));
        }
        game.screen().__picture_submitted();
        #[cfg(thrum_ui)]
        if let Some(interface) = &self.world.interface {
            let mut shown = game.screens.active().primary().interface.borrow_mut();
            interface.borrow_mut().submitted(&mut shown, now);
        }
        Ok(())
    }

    /// The last committed tick.
    pub(in crate::game::play) fn tick(&self) -> u64 {
        self.world.game.borrow_mut().committed_tick()
    }

    /// Whether the recording that plays the game has ended.
    pub(in crate::game::play) fn is_over(&self) -> bool {
        self.world.game.borrow_mut().session.replay_finished()
    }

    pub(in crate::game::play) fn world(&self) -> &World {
        &self.world
    }
}

impl World {
    /// Write what a player would have heard of this run.
    pub(in crate::game::play) fn write_heard(&self, file: &Path) -> crate::Result {
        let heard = self.game.borrow_mut().hear_last(f64::INFINITY);
        let heard = heard.ok_or_else(|| {
            crate::Error::invalid("listen", "this game has no cooked sounds or music to hear")
        })?;
        heard.save(file)
    }
}
