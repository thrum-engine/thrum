//! Keep scheduling, drawable leases and the first visible frame in step
//! when AppKit obscures or reveals a window.
use super::{App, WindowGame};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum WindowVisibility {
    Visible,
    Occluded,
    OccludedDuringModeChange,
}

impl<G: WindowGame + 'static> App<G> {
    pub(super) fn observe_occlusion(&mut self, occluded: bool) -> Result<(), String> {
        self.sample_output()?;
        if self.presented == 0 {
            self.first_submission
                .visibility(!occluded, self.origin.elapsed(), self.display_tick);
        }
        let held = self.output_mode.held();
        if occluded {
            if self.window_visibility != WindowVisibility::Visible {
                return Ok(());
            }
            self.window_occlusions += 1;
            self.window_visibility = if held {
                WindowVisibility::OccludedDuringModeChange
            } else {
                WindowVisibility::Occluded
            };
            if held {
                // AppKit moves the window between Spaces. The drawable can
                // become temporarily unavailable while its configuration stays valid.
                return Ok(());
            }
            self.show_to_frame_threads(false);
        } else {
            self.show_to_frame_threads(true);
            let previous =
                std::mem::replace(&mut self.window_visibility, WindowVisibility::Visible);
            if held || previous != WindowVisibility::Occluded {
                return Ok(());
            }
        }
        self.invalidate_surface()
    }

    /// An unattended window takes nothing from the owner's own work, so its threads keep
    /// the class they started at.
    pub(super) fn show_to_frame_threads(&mut self, shown: bool) {
        self.frame_visibility
            .on_show(shown && self.placement.unattended().is_none());
    }
}
