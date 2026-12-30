//! Keep scheduling, drawable leases and the first visible frame in step
//! when AppKit obscures or reveals a window.
use super::frame_class;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum State {
    #[default]
    Visible,
    Occluded,
    OccludedDuringModeChange,
}

#[derive(Default)]
pub(super) struct WindowVisibility {
    threads: frame_class::Visibility,
    state: State,
    occlusions: u64,
}

impl WindowVisibility {
    pub(super) const fn occlusions(&self) -> u64 {
        self.occlusions
    }

    /// An unattended window leaves the worker threads at their original scheduling class.
    pub(super) fn show(&mut self, interactive: bool) {
        self.threads.on_show(interactive);
    }

    /// Return whether the window has to retire its surface epoch.
    pub(super) fn observe(&mut self, occluded: bool, held: bool, interactive: bool) -> bool {
        if occluded {
            if self.state != State::Visible {
                return false;
            }
            self.occlusions += 1;
            if held {
                // AppKit moves the window between Spaces. A hidden drawable can stay configured.
                self.state = State::OccludedDuringModeChange;
                return false;
            }
            self.state = State::Occluded;
            self.threads.on_show(false);
            true
        } else {
            self.show(interactive);
            let previous = std::mem::replace(&mut self.state, State::Visible);
            !held && previous == State::Occluded
        }
    }
}

#[cfg(test)]
mod tests {
    use super::WindowVisibility;

    #[test]
    fn only_a_normal_occlusion_and_unheld_reveal_retire_the_surface() {
        let mut visibility = WindowVisibility::default();
        for (hidden, held, retire, occlusions) in [
            (true, true, false, 1),
            (true, false, false, 1),
            (false, false, false, 1),
            (true, false, true, 2),
            (false, true, false, 2),
            (true, false, true, 3),
            (false, false, true, 3),
            (false, false, false, 3),
        ] {
            assert_eq!(visibility.observe(hidden, held, false), retire);
            assert_eq!(visibility.occlusions(), occlusions);
        }
    }
}
