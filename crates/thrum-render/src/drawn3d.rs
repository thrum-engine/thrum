//! Packed particle, line and decal records shared by one writer and its view.
//! Only the paired renderer binds pages and touches the device.
use crate::contribution::FeatureEntry;

mod gpu;
mod pick;
mod picture;
#[cfg(test)]
mod tests;

pub use picture::{DRAWN, Drawing, Mark, PASS, Quad, Records, Source, look};

/// Make a writer and a drawer with the same limits and independent of every other view.
pub fn pair(capacity: u32, decals: usize) -> (Records, Box<dyn FeatureEntry>) {
    let (writer, reader) = picture::channel(capacity, decals);
    (writer, Box::new(gpu::Drawer::new(reader, capacity, decals)))
}
