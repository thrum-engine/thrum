//! A field owns a direct-mapped cache of fully encoded shape texels.
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};

/// Shape volume extent on each axis.
pub const SHAPE_SIZE: u32 = 128;

const SHAPE_CACHE_SIZE: usize = 1024;
const _: () = assert!(SHAPE_SIZE.pow(3) < u32::MAX);

#[derive(Default)]
pub(crate) struct ShapeTexels(OnceLock<Box<[AtomicU64; SHAPE_CACHE_SIZE]>>);

impl ShapeTexels {
    pub(super) fn lookup(&self, texel: [u32; 3], fill: impl FnOnce() -> [f64; 4]) -> [f64; 4] {
        let [x, y, z] = texel;
        let index = u64::from((z * SHAPE_SIZE + y) * SHAPE_SIZE + x);
        let hash = (index ^ (index >> 17)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let at = usize::try_from(hash >> (u64::BITS - SHAPE_CACHE_SIZE.ilog2()))
            .expect("bounded cache slot");
        let slots = self
            .0
            .get_or_init(|| Box::new([const { AtomicU64::new(0) }; SHAPE_CACHE_SIZE]));
        // A field fixes the seed. One word holds both the wrapped texel index
        // (plus one for the empty sentinel) and the four bytes sampled by the GPU.
        // A racing replacement can cost a miss but never mix another texel's bytes.
        let key = index + 1;
        let word = slots[at].load(Ordering::Relaxed);
        let bytes = if word >> 32 == key {
            let [a, b, c, d, ..] = word.to_le_bytes();
            [a, b, c, d]
        } else {
            let bytes = fill().map(unorm);
            let word = (key << 32) | u64::from(u32::from_le_bytes(bytes));
            slots[at].store(word, Ordering::Relaxed);
            bytes
        };
        bytes.map(|sample| f64::from(sample) / 255.0)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "volume channels are in 0..=1 and rounded to the nearest byte"
)]
pub(super) fn unorm(value: f64) -> u8 {
    (value * 255.0).round() as u8
}
