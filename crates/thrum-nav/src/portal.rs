//! Passage through an opening, independently of what makes it change.
use thrum_core::profile::Number;

/// The motion of the obstacle in the plane of the opening.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TravelState {
    /// The aperture is unchanged.
    Still,
    /// The aperture is increasing.
    Opening,
    /// The aperture is decreasing.
    Closing,
    /// A fixed obstruction stopped travel.
    Blocked,
}

/// A geometric observation. Different agents can use the same observation
/// without changing the route or clearance of any other agent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavPortalState {
    /// Horizontal opening left free, in metres.
    pub clear_width: Number,
    /// Vertical opening left free, in metres.
    pub clear_height: Number,
    /// Whether this opening can still grow or shrink.
    pub travel_state: TravelState,
    /// Identity of these clearance inputs, independent of the observing agent.
    pub obstacle_revision: u64,
}

impl NavPortalState {
    /// Test the aperture as it stands, even when travel stopped part way.
    pub fn admits(self, radius: Number, height: Number) -> bool {
        radius > Number::ZERO
            && height >= radius + radius
            && self.clear_width >= radius + radius
            && self.clear_height >= height
    }
}
