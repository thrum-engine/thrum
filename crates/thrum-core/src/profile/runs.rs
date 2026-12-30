//! Long runs of known bytes in a digest, folded without visiting each byte.
//!
//! FNV-1a takes a byte with an exclusive or, which reaches only the low eight bits of the
//! state, and a multiplication. So for any string of bytes the state that comes out is the
//! state that went in times a constant, plus an amount that only the low eight bits of the
//! state that went in decide. A string whose 256 amounts are known costs one multiplication,
//! however long it is, and gives exactly the digest that its bytes would.

use std::sync::atomic::{AtomicU64, Ordering};

use super::{Digest, Into, factor, hashed};

fn low(state: u64) -> usize {
    usize::from(state.to_le_bytes()[0])
}

/// What one string of bytes adds to a state, by the state's low eight bits.
struct Added {
    factor: u64,
    by_low: Box<[u64; 256]>,
}

impl Added {
    fn after(&self, state: u64) -> u64 {
        state
            .wrapping_mul(self.factor)
            .wrapping_add(self.by_low[low(state)])
    }

    fn of(factor: u64, after: impl Fn(u64) -> u64) -> Self {
        let mut by_low = Box::new([0; 256]);
        for (state, added) in (0..).zip(by_low.iter_mut()) {
            *added = after(state).wrapping_sub(factor.wrapping_mul(state));
        }
        Self { factor, by_low }
    }
}

/// One string of bytes that a digest takes many times over.
pub(crate) struct Repeated {
    unit: Vec<u8>,
    /// The string once, twice, four times and so on.
    doubled: Vec<Added>,
}

impl Repeated {
    /// Prepare to append `unit` up to `most` times over.
    pub(crate) fn new(unit: &[u8], most: usize) -> Self {
        let mut doubled: Vec<Added> = Vec::new();
        for _ in 0..most.bit_width() {
            let next = match doubled.last() {
                None => Added::of(factor(unit.len()), |state| hashed(state, unit)),
                Some(half) => Added::of(half.factor.wrapping_mul(half.factor), |state| {
                    half.after(half.after(state))
                }),
            };
            doubled.push(next);
        }
        Self {
            unit: unit.to_vec(),
            doubled,
        }
    }

    pub(crate) fn append(&self, digest: &mut Digest<'_>, times: usize) {
        if !matches!(digest.into, Into::Hashed) || times >> self.doubled.len() != 0 {
            for _ in 0..times {
                digest.bytes(&self.unit);
            }
            return;
        }
        for (index, doubled) in self.doubled.iter().enumerate() {
            if times >> index & 1 != 0 {
                digest.state = doubled.after(digest.state);
            }
        }
    }
}

/// How many numbers of a [`Countdown`] are folded at once.
const BLOCK: usize = 256;

/// The numbers from one down to zero, as little-endian `u32`s: the order in which a world hands
/// out the slots it never used. What a block of them adds is remembered the first time it is
/// worked out, so later digests of the same numbers read a number a block.
pub(crate) struct Countdown {
    len: usize,
    /// By block, then by the state's low eight bits. Zero is not known yet.
    added: Box<[AtomicU64]>,
}

impl Countdown {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            len,
            added: std::iter::repeat_with(AtomicU64::default)
                .take(len / BLOCK * 256)
                .collect(),
        }
    }

    fn number(&self, index: usize) -> [u8; 4] {
        u32::try_from(self.len - 1 - index)
            .expect("a slot's number fits u32")
            .to_le_bytes()
    }

    /// Append the first `count` numbers. Returns how many were hashed one by one.
    pub(crate) fn append(&self, digest: &mut Digest<'_>, count: usize) -> usize {
        debug_assert!(count <= self.len);
        let blocks = if matches!(digest.into, Into::Hashed) {
            count / BLOCK
        } else {
            0
        };
        let mut hashed = 0;
        for block in 0..blocks {
            let before = digest.state;
            let raised = before.wrapping_mul(factor(BLOCK * 4));
            let known = &self.added[block * 256 + low(before)];
            let added = known.load(Ordering::Relaxed);
            if added != 0 {
                digest.state = raised.wrapping_add(added);
                continue;
            }
            for index in block * BLOCK..(block + 1) * BLOCK {
                digest.bytes(&self.number(index));
            }
            hashed += BLOCK;
            known.store(digest.state.wrapping_sub(raised), Ordering::Relaxed);
        }
        for index in blocks * BLOCK..count {
            digest.bytes(&self.number(index));
        }
        hashed + count - blocks * BLOCK
    }
}

#[cfg(test)]
mod tests {
    use super::{Countdown, Digest, Repeated};
    use crate::profile::{StateBytes, StateEncode};

    fn plain(start: u64, bytes: &[u8]) -> u64 {
        let mut digest = Digest::from_state(start);
        digest.bytes(bytes);
        digest.finish()
    }

    const STARTS: [u64; 5] = [0, 1, 0xcbf2_9ce4_8422_2325, u64::MAX, 0x1234_5678_9abc_def0];

    #[test]
    fn a_run_gives_the_digest_of_its_bytes() {
        let unit = [0_u8, 1, 0, 0, 7, 255, 0];
        let repeated = Repeated::new(&unit, 300);
        for start in STARTS {
            for count in [0, 1, 2, 3, 31, 300, 511, 700] {
                let mut digest = Digest::from_state(start);
                repeated.append(&mut digest, count);
                assert_eq!(digest.finish(), plain(start, &unit.repeat(count)));
                let mut digest = Digest::from_state(start);
                digest.zeros(count);
                assert_eq!(digest.finish(), plain(start, &vec![0; count]));
            }
            for value in [0_u64, 1, 255, 256, 0xff00, 1 << 56, u64::MAX] {
                let mut digest = Digest::from_state(start);
                value.encode(&mut digest);
                assert_eq!(digest.finish(), plain(start, &value.to_le_bytes()));
                let wide = u128::from(value) << 40;
                let mut digest = Digest::from_state(start);
                wide.encode(&mut digest);
                assert_eq!(digest.finish(), plain(start, &wide.to_le_bytes()));
            }
        }
    }

    #[test]
    fn a_countdown_gives_the_digest_of_its_numbers_and_reads_them_once() {
        const LEN: usize = 1_000;
        let countdown = Countdown::new(LEN);
        let bytes: Vec<u8> = (0..1_000_u32).rev().flat_map(u32::to_le_bytes).collect();
        for start in STARTS {
            for count in [LEN, 0, 255, 256, 700] {
                let mut digest = Digest::from_state(start);
                countdown.append(&mut digest, count);
                assert_eq!(digest.finish(), plain(start, &bytes[..count * 4]));
            }
            let mut digest = Digest::from_state(start);
            assert_eq!(countdown.append(&mut digest, LEN), LEN % 256);
        }
    }

    #[test]
    fn a_recording_of_a_run_holds_its_bytes() {
        let mut held = StateBytes::new(4_000);
        held.record(|digest| {
            digest.zeros(300);
            Repeated::new(&[3, 4], 8).append(digest, 5);
            Countdown::new(400).append(digest, 300);
            7_u64.encode(digest);
        });
        let mut expected = vec![0; 300];
        expected.extend([3, 4].repeat(5));
        expected.extend((100..400_u32).rev().flat_map(u32::to_le_bytes));
        expected.extend(7_u64.to_le_bytes());
        assert_eq!(held.into_bytes(), Some(expected));
        let mut small = StateBytes::new(10);
        small.record(|digest| digest.zeros(usize::MAX));
        assert_eq!(small.into_bytes(), None);
    }
}
