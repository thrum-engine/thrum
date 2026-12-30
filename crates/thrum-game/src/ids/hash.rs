//! Integer hashing for entity lookup and repeatable samples.

use std::hash::Hasher;

/// Hashes an entity's identity, which is already well mixed, with one multiply.
#[derive(Default)]
pub(crate) struct IdentityHasher(u64);

impl Hasher for IdentityHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(byte)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }

    fn write_u128(&mut self, value: u128) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the halves are folded on purpose"
        )]
        let folded = (value as u64) ^ ((value >> 64) as u64);
        self.0 = (self.0 ^ folded).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// Mix a seed for terrain scatter and screen effects.
pub(crate) fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The same 24 bits for each seed and channel on every target.
pub(crate) fn unit_f32(seed: u64, channel: u64) -> f32 {
    let bits = mix64(seed ^ channel.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 40;
    #[expect(clippy::cast_precision_loss, reason = "24-bit mantissa exact in f32")]
    let value = (bits as f32) / ((1_u32 << 24) as f32);
    value
}
