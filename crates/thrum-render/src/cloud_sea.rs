//! A bank of moving cloud below a 3D scene, available with or without weather.
use std::sync::{Arc, Mutex, PoisonError};

use crate::contribution::SceneContribution;
use bytemuck::{Pod, Zeroable};

mod billows;
mod gpu;
#[cfg(test)]
mod tests;

/// How far below its highest billows the deepest hollow of the cloud is, in metres.
const DEEP: f32 = 40.0;
/// The wind that takes it along, in metres a second.
const WIND: [f32; 2] = [1.1, 0.4];

/// One picture's cloud. `cloud_sea/sea.wgsl` declares the same.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
struct Sea {
    top: f32,
    deep: f32,
    drift: [f32; 2],
}

/// What a picture shows of it, shared with the part that draws.
type Shared = Arc<Mutex<Option<Sea>>>;

/// The height and motion supplied to a view's cloud pass.
#[derive(Clone, Default)]
pub struct Bank {
    shared: Shared,
}

impl Bank {
    /// Build the pass for this view.
    pub fn drawer(&self) -> Box<dyn SceneContribution> {
        Box::new(gpu::Drawer::new(Arc::clone(&self.shared)))
    }

    /// Show the bank for this moment or clear it in a scene with open sky.
    pub fn show(&self, top: Option<f32>, seconds: f64) {
        let sea = top.filter(|top| top.is_finite()).map(|top| Sea {
            top,
            deep: DEEP,
            drift: WIND.map(|wind| drifted(wind, seconds)),
        });
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = sea;
    }

    /// Height in this view's last published picture.
    pub fn height(&self) -> Option<f32> {
        self.shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map(|sea| sea.top)
    }
}

/// How far the wind has gone.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a distance that starts again long before a float is too coarse"
)]
fn drifted(wind: f32, seconds: f64) -> f32 {
    // The cloud jumps once in ten days.
    const ROUND: f64 = 1_000_000.0;
    (f64::from(wind) * seconds).rem_euclid(ROUND) as f32
}
