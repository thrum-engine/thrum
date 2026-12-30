use std::time::Duration;

use thrum_core::sim::{DrivenWorld, WorldAdvance, WorldDriver, WorldPublication};

use crate::extract::SourceTick;

use crate::error::frame::FrameError;

/// A world observer backed by one authoritative clock or its resident lane.
pub trait FrameWorld {
    /// Immutable committed page lease.
    type Page;
    /// Latest committed authority identity, possibly newer than its publication.
    fn source(&self) -> SourceTick;
    /// Authoritative fixed timestep; override for a non-default world recipe.
    fn tick_duration(&self) -> Duration {
        Duration::from_secs_f64(1.0 / 60.0)
    }
    /// Whether the current committed endpoint has an available publication.
    fn has_current_page(&self) -> bool;
    /// Sample screen movement and outstanding audio after routing input.
    /// Hosts lacking a complete account always draw.
    fn presentation_activity(&self) -> Option<PresentationActivity> {
        None
    }
    /// Acknowledge redraw requests only after the whole display was submitted.
    fn presented(&mut self) {}
    /// Whether authoritative work runs independently of the render caller.
    fn is_threaded(&self) -> bool;
    /// Advance inline authority or observe resident authority at monotonic time.
    /// # Errors
    /// Returns an authoritative clock, game or lane failure.
    fn advance(&mut self, now: Duration) -> Result<WorldAdvance, FrameError>;
    /// Lease a page with its actual committed identity.
    /// # Errors
    /// Returns a publication failure without changing authority.
    fn publication(&mut self) -> Result<WorldPublication<Self::Page>, FrameError>;
    /// Sample a display target without advancing authority.
    fn presentation_alpha_at(&self, lead: Duration) -> f32;
    /// Phase at the same consumed target, taken directly from the world's clock.
    fn display_phase_at(&self, lead: Duration) -> f32;
    /// Whether this world's retained clock sample consumes a target.
    fn is_interpolating(&self) -> bool;
    /// Host due time of the retained tick; `None` for endpoint-only clocks.
    fn tick_due_time(&self) -> Option<Duration>;
}

impl<D: WorldDriver> FrameWorld for DrivenWorld<D> {
    type Page = D::Page;

    fn source(&self) -> SourceTick {
        let (id, timeline) = self.endpoint();
        SourceTick {
            epoch: id.epoch.0,
            timeline,
            tick: id.tick,
        }
    }

    fn tick_duration(&self) -> Duration {
        self.tick_duration()
    }

    fn has_current_page(&self) -> bool {
        self.has_current_page()
    }

    fn is_threaded(&self) -> bool {
        false
    }

    fn advance(&mut self, now: Duration) -> Result<WorldAdvance, FrameError> {
        self.advance(now)
            .map_err(|error| FrameError::World(error.to_string()))
    }

    fn publication(&mut self) -> Result<WorldPublication<Self::Page>, FrameError> {
        self.publication()
            .map_err(|error| FrameError::World(error.to_string()))?
            .ok_or(FrameError::InvalidState("missing driven world publication"))
    }

    fn presentation_alpha_at(&self, lead: Duration) -> f32 {
        self.presentation_alpha_at(lead)
    }

    fn display_phase_at(&self, lead: Duration) -> f32 {
        self.display_phase_at(lead)
    }

    fn is_interpolating(&self) -> bool {
        self.is_interpolating()
    }

    fn tick_due_time(&self) -> Option<Duration> {
        self.tick_due_time()
    }
}

/// Work the presentation still owes on the current publication.
#[derive(Clone, Copy, Debug, Default)]
pub struct PresentationActivity {
    /// A frame used the screen clock or a camera, input or control is moving.
    pub moving: bool,
    /// At least one listener still has a sound in transit.
    pub travelling: bool,
}

/// A still world is necessary but insufficient to leave a picture on screen.
#[derive(Clone, Copy, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "seven independent wake sources, any one sufficient"
)]
pub struct IdleReadiness {
    pub(super) same_endpoint: bool,
    pub(super) presentation: PresentationActivity,
    pub(super) changing_shader: bool,
    pub(super) settled: bool,
    pub(super) picture_waits: bool,
    pub(super) in_flight_presents: usize,
}

impl IdleReadiness {
    /// All seven votes must agree. Display admission still polls input and
    /// advances the clock while GPU presentation sleeps.
    #[must_use]
    pub const fn can_sleep(self) -> bool {
        self.same_endpoint
            && !self.presentation.moving
            && !self.changing_shader
            && self.settled
            && !self.picture_waits
            && !self.presentation.travelling
            && self.in_flight_presents == 0
    }
}

#[cfg(test)]
mod tests {
    use super::{IdleReadiness, PresentationActivity};

    #[test]
    fn each_wake_source_alone_requires_a_picture() {
        let quiet = IdleReadiness {
            same_endpoint: true,
            presentation: PresentationActivity::default(),
            changing_shader: false,
            settled: true,
            picture_waits: false,
            in_flight_presents: 0,
        };
        assert!(quiet.can_sleep());
        for vote in 0..7 {
            let mut active = quiet;
            match vote {
                0 => active.same_endpoint = false,
                1 => active.presentation.moving = true,
                2 => active.changing_shader = true,
                3 => active.settled = false,
                4 => active.picture_waits = true,
                5 => active.presentation.travelling = true,
                _ => active.in_flight_presents = 1,
            }
            assert!(!active.can_sleep(), "{active:?}");
        }
    }
}
