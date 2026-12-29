//! Row selection for one mutable rule parameter. The indices are into its
//! ordered matches, independent of world slots and physical storage.

const WIDTH: usize = u64::BITS as usize;

#[derive(Default)]
pub(super) struct Touched {
    all: bool,
    bits: Vec<u64>,
    occupied: Vec<usize>,
}

impl Touched {
    pub(super) fn clear(&mut self) {
        self.all = false;
        for word in self.occupied.drain(..) {
            self.bits[word] = 0;
        }
    }

    /// Iterators and the worker crew use a single dense pass. A row
    /// that was never lent has no pending value and produces no write.
    pub(super) const fn all(&mut self) {
        self.all = true;
    }

    pub(super) fn record(&mut self, index: usize) {
        if self.all {
            return;
        }
        let word = index / WIDTH;
        if self.bits.len() <= word {
            self.bits.resize(word + 1, 0);
        }
        let bits = &mut self.bits[word];
        if *bits == 0 {
            self.occupied.push(word);
        }
        *bits |= 1 << (index % WIDTH);
    }

    pub(super) fn journal<'a, T>(&'a mut self, rows: &'a mut [T]) -> Journal<'a, T> {
        if !self.all {
            self.occupied.sort_unstable();
        }
        Journal {
            rows,
            touched: self,
        }
    }

    fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.occupied.iter().flat_map(|&word| {
            let mut bits = self.bits[word];
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let index = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                Some(word * WIDTH + index)
            })
        })
    }
}

/// Each column receives the same ordered set. The slice iterator can
/// jump over untouched rows without lending one more than once.
pub(crate) struct Journal<'a, T> {
    rows: &'a mut [T],
    touched: &'a Touched,
}

impl<T> Journal<'_, T> {
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let mut rows = self.rows.iter_mut();
        let touched = self.touched;
        let mut indices = touched.indices();
        let mut next = 0;
        std::iter::from_fn(move || {
            let index = if touched.all { next } else { indices.next()? };
            let row = rows.nth(index - next)?;
            next = index + 1;
            Some(row)
        })
    }
}
