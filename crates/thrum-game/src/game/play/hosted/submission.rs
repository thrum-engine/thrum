//! Publish one display sample after its window and all of its viewers
//! have submitted. Refused pictures leave the presentation draft intact.

use super::{RunningGame, Source};

impl Source {
    /// Sprites drawn with no entity that the scene's limit refused, over the run.
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    pub(in super::super) const fn dropped_drawn(&self) -> u64 {
        self.dropped_drawn
    }

    #[cfg(all(thrum_ui, target_os = "ios"))]
    pub(in super::super) fn set_interface_output(&self, output: thrum_app::OutputMetrics) {
        if let Some(interface) = &self.interface {
            interface.borrow_mut().output(output);
        }
    }

    /// Start a host frame: forget the last frame's picture and remember the
    /// latest submission, so [`Self::commit_submission`] sees only this frame's.
    pub(in super::super) fn begin_frame(&mut self, prior: Option<u64>) {
        self.prior_submission.set(prior);
        self.drawn.set(false);
        self.recycle_picture();
    }

    /// Commit the picture this frame drew once the host has submitted it:
    /// the screen's interface swaps in (pauses and input contexts take effect),
    /// burst lifetimes start, and the camera rig keeps its damping. Every host
    /// (Mac, web and iOS) calls this after its frame; returns whether a new
    /// picture was committed.
    pub(in super::super) fn commit_submission(
        &self,
        game: &mut RunningGame,
        latest: Option<u64>,
    ) -> bool {
        let submitted = latest != self.prior_submission.get() && self.drawn.get();
        if submitted {
            self.prior_submission.set(latest);
            if game.frozen_trace() {
                return true;
            }
            game.screen().__picture_submitted();
            #[cfg(feature = "dev")]
            if let Some(link) = game.session.link_mut() {
                {
                    link.settling = link.settling.saturating_sub(1);
                }
                if let Some(hands) = &mut link.hands {
                    hands.picture_shown();
                }
            }
            #[cfg(thrum_ui)]
            if let Some(interface) = &self.interface {
                let mut display = interface.borrow_mut();
                let mut shown = game.screens.active().primary().interface.borrow_mut();
                display.submitted(&mut shown, game.screens.active().primary().observed);
                display.tell(&shown, game.screens.active().primary().observed);
            }
        }
        submitted
    }
}
