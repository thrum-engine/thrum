//! Airborne weather for one view. Surface rain belongs to the scene.
use crate::features::publication::Publisher;

use crate::contribution::FeatureEntry;
mod air;
pub use air::{
    ActiveDraws, BOLT_MIN_INTENSITY, FLAG_BOLT, FLAG_LEAVES, FLAG_RAIN, FLAG_SAND, FLAG_SHAFTS,
    FLAG_SNOW, FLAG_SPINDRIFT, FLAG_VEIL, Falling, LAMPS, Lamp, active_draws,
};

mod gpu;
#[cfg(test)]
mod tests;

/// Per-view handoff of the complete airborne weather record.
#[derive(Default)]
pub struct Publication {
    weather: Publisher<Falling>,
}

impl Publication {
    /// Construct the pass once, when weather first needs it.
    pub fn drawer(&self) -> Box<dyn FeatureEntry> {
        Box::new(gpu::Drawer::new(self.weather.reader()))
    }

    /// Clear the previous frame whenever this scene has no airborne weather.
    pub fn publish(&self, value: Option<&Falling>) {
        self.weather.publish(value.copied());
    }

    /// Snapshot of the uniform last sent to this view.
    pub fn current(&self) -> Option<Falling> {
        self.weather.current()
    }
}
