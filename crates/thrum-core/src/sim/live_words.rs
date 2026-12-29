//! A capacity-sized, address-stable membership map with a separate scan bound.
//! Removing the final bit of a word at the high end trims all trailing zeros.
//! No generation, free-list order or change tick is inferred from this bound.

#[derive(Clone)]
pub(super) struct LiveWords {
    bits: Vec<u64>,
    live_high_word: usize,
}

impl LiveWords {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            bits: vec![0; capacity.div_ceil(64)],
            live_high_word: 0,
        }
    }

    /// The logical prefix for scans. A direct, checked lookup may need any
    /// address in the full backing store instead.
    pub(super) fn words(&self) -> &[u64] {
        &self.bits[..self.live_high_word]
    }

    pub(super) fn full(&self) -> &[u64] {
        &self.bits
    }

    pub(super) fn set(&mut self, row: usize, present: bool) {
        let word = row / 64;
        let bit = 1_u64 << (row % 64);
        if present {
            self.bits[word] |= bit;
            self.live_high_word = self.live_high_word.max(word + 1);
        } else {
            self.bits[word] &= !bit;
            if word + 1 == self.live_high_word {
                while self.live_high_word > 0 && self.bits[self.live_high_word - 1] == 0 {
                    self.live_high_word -= 1;
                }
            }
        }
    }

    pub(super) fn clear(&mut self) {
        self.bits[..self.live_high_word].fill(0);
        self.live_high_word = 0;
    }

    pub(super) fn slots(&self) -> impl Iterator<Item = usize> + '_ {
        self.words().iter().enumerate().flat_map(|(word, &bits)| {
            std::iter::successors((bits != 0).then_some(bits), |&bits| {
                let bits = bits & (bits - 1);
                (bits != 0).then_some(bits)
            })
            .map(move |bits| word * 64 + bits.trailing_zeros() as usize)
        })
    }

    pub(super) fn capacity(&self) -> usize {
        self.bits.capacity()
    }
}
