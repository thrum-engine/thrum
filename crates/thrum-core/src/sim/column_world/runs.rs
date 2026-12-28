//! Lossless runs inside a bounded world image. The digest always consumes the
//! original canonical bytes. Decoding expands straight into the charged column
//! and slot storage, never into a second, attacker-sized image.

use crate::profile::{Digest, StateDecode, StateDecodeError as Error, StateEncode, StateReader};

use super::{ColumnWorld, Slot};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(in crate::sim) enum Encoding {
    Canonical,
    Runs,
}

impl ColumnWorld {
    pub(in crate::sim) fn image_encoding(&self) -> Encoding {
        // For a small world or a full one there are few gaps to buy back the
        // run counts. One whole word of vacancies suffices to use the run wire.
        if self.capacity() - self.live >= 64 {
            Encoding::Runs
        } else {
            Encoding::Canonical
        }
    }

    pub(super) fn write_runs(&self, sink: &mut Digest<'_>) {
        let used = &self.slots[..self.ever_used_slots];
        // An undone birth may have extended the local scan bound. Coalesce
        // the restored pristine suffix so the wire never depends on that fact.
        let end = last_changed(used, Slot::UNUSED);
        for run in used[..end].chunk_by(|a, b| a == b) {
            let slot = &run[0];
            if slot.stable.is_some() {
                slot.encode(sink);
            } else {
                vacant(slot, run.len(), sink);
            }
        }
        if end < self.capacity() {
            vacant(&Slot::UNUSED, self.capacity() - end, sink);
        }
    }

    pub(super) fn write_free_stack(&self, sink: &mut Digest<'_>) {
        let mut ordered = self.capacity() - self.ever_used_slots;
        while ordered < self.free.len()
            && self.free[ordered] as usize == self.capacity() - 1 - ordered
        {
            ordered += 1;
        }
        (self.free.len() as u64).encode(sink);
        count(ordered, sink);
        // Keep every returned slot in LIFO order, including holes and slots
        // whose generations differ from their neighbours.
        for value in &self.free[ordered..] {
            value.encode(sink);
        }
    }
}

fn last_changed<T: PartialEq + Copy>(values: &[T], original: T) -> usize {
    values
        .iter()
        .rposition(|v| *v != original)
        .map_or(0, |i| i + 1)
}

fn count(value: usize, sink: &mut Digest<'_>) {
    u32::try_from(value)
        .expect("validated slot count")
        .encode(sink);
}

fn vacant(slot: &Slot, length: usize, sink: &mut Digest<'_>) {
    false.encode(sink);
    slot.generation.encode(sink);
    count(length, sink);
    slot.structural_tick.encode(sink);
}

pub(super) fn read_count(reader: &mut StateReader<'_>, remaining: usize) -> Result<usize, Error> {
    let count = u32::decode(reader)? as usize;
    if count == 0 || count > remaining {
        return Err(Error::Invalid);
    }
    Ok(count)
}

pub(super) fn write_ticks(used: &[u64], capacity: usize, sink: &mut Digest<'_>) {
    let end = last_changed(used, 0);
    for run in used[..end].chunk_by(|a, b| a == b) {
        count(run.len(), sink);
        run[0].encode(sink);
    }
    if end < capacity {
        count(capacity - end, sink);
        0_u64.encode(sink);
    }
}

impl Encoding {
    pub(super) fn read_ticks(
        self,
        reader: &mut StateReader<'_>,
        mut ticks: &mut [u64],
        current: u64,
    ) -> Result<(), Error> {
        while !ticks.is_empty() {
            let length = match self {
                Self::Canonical => 1,
                Self::Runs => read_count(reader, ticks.len())?,
            };
            let tick = u64::decode(reader)?;
            if tick > current {
                return Err(Error::Invalid);
            }
            let (run, rest) = ticks.split_at_mut(length);
            run.fill(tick);
            ticks = rest;
        }
        Ok(())
    }

    /// The number of absent slots before the next value. The final gap ends
    /// exactly at capacity, so no additional end marker is needed.
    pub(in crate::sim) fn gap(self, sink: &mut Digest<'_>, absent: usize, value: bool) {
        match self {
            Self::Canonical => {
                sink.zeros(absent);
                if value {
                    true.encode(sink);
                }
            }
            Self::Runs if absent != 0 || value => {
                let short = u8::try_from(absent).unwrap_or(u8::MAX);
                short.encode(sink);
                if short == u8::MAX {
                    count(absent, sink);
                }
            }
            Self::Runs => {}
        }
    }

    pub(super) fn skip(
        self,
        reader: &mut StateReader<'_>,
        remaining: usize,
    ) -> Result<usize, Error> {
        match self {
            Self::Canonical => {
                let mut count = 0;
                while count < remaining && !bool::decode(reader)? {
                    count += 1;
                }
                Ok(count)
            }
            Self::Runs => {
                let short = u8::decode(reader)?;
                let length = if short == u8::MAX {
                    let n = read_count(reader, remaining)?;
                    if n < usize::from(u8::MAX) {
                        return Err(Error::Invalid);
                    }
                    n
                } else {
                    usize::from(short)
                };
                if length > remaining {
                    return Err(Error::Invalid);
                }
                Ok(length)
            }
        }
    }
}
