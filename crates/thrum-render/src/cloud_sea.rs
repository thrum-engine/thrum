//! A bank of moving cloud below a 3D scene, available with or without weather.
use crate::features::publication::Publisher;

use crate::contribution::FeatureEntry;
use sea::Sea;
mod sea;

mod billows;
mod gpu;
#[cfg(test)]
mod tests;

/// The height and motion supplied to a view's cloud pass.
#[derive(Clone, Default)]
pub struct Bank {
    bank: Publisher<Sea>,
}

impl Bank {
    /// Build the pass for this view.
    pub fn drawer(&self) -> Box<dyn FeatureEntry> {
        Box::new(gpu::Drawer::new(self.bank.reader()))
    }

    /// Show the bank for this moment or clear it in a scene with open sky.
    pub fn show(&self, top: Option<f32>, seconds: f64) {
        self.bank
            .publish(top.and_then(|height| Sea::at(height, seconds)));
    }

    /// Height in this view's last published picture.
    pub fn height(&self) -> Option<f32> {
        self.bank.current().map(|sea| sea.top)
    }
}
