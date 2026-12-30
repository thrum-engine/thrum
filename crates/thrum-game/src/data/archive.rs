//! Slot rows with extra in-memory material fields. The decoder must both
//! enforce the previous row bound and account for everything it retains.
//! Keep the bytes of a successfully decoded sequence with its own catalog
//! and clock. Neither live edits nor a later game can change its meaning.

use super::{DataReader, ImageSource, InvalidData, SaveTick};
use std::sync::Arc;
use thrum_core::profile::StateReader;

#[derive(Clone)]
pub(crate) struct SavedRows {
    bytes: Arc<[u8]>,
    catalog: Arc<dyn ImageSource>,
    clock: SaveTick,
    allowance: usize,
}

pub(crate) struct Reservation<'storage> {
    initial: &'storage [u8],
    catalog: Arc<dyn ImageSource>,
    clock: SaveTick,
    allowance: usize,
    charged: usize,
}

impl SavedRows {
    /// Charge the whole vector before allocating it. A material that grew
    /// on the host may instead keep its encoded rows. Its original stride
    /// still limits the count, even for an absent option in a large array.
    pub(crate) fn reserve<'storage, Row>(
        reader: &mut DataReader<'_, 'storage>,
        count: usize,
        growth: usize,
        minimum: usize,
    ) -> Result<Option<Reservation<'storage>>, InvalidData> {
        let saving = if count == 0 || growth == 0 {
            None
        } else {
            reader
                .2
                .zip(reader.content().and_then(ImageSource::retain_for_save))
        };
        let stride = size_of::<Row>();
        let width = if saving.is_some() {
            stride.saturating_sub(growth).max(minimum)
        } else {
            stride
        };
        let charged = count.checked_mul(width).ok_or(InvalidData)?;
        reader
            .0
            .charge_allocation(charged)
            .map_err(|_| InvalidData)?;
        Ok(saving.map(|(clock, catalog)| Reservation {
            initial: reader.0.unread(),
            clock,
            catalog,
            allowance: reader.0.remaining_budget(),
            charged,
        }))
    }

    pub(crate) const fn heap(len: usize) -> usize {
        len.saturating_add(size_of::<[usize; 2]>())
    }

    pub(crate) fn iter<'a, T>(
        &'a self,
        count: usize,
        mut read: impl FnMut(&mut DataReader<'_, '_>) -> T + 'a,
    ) -> impl Iterator<Item = T> + 'a {
        let mut bytes =
            StateReader::new(&self.bytes, self.allowance).expect("a checked save field");
        (0..count).map(move |_| {
            let mut reader = DataReader::checking(&mut bytes, self.catalog.as_ref());
            reader.2 = Some(self.clock);
            read(&mut reader)
        })
    }
}

impl Reservation<'_> {
    /// The caller has read and checked every row. Count the bytes and the
    /// caller's side table before making the owning copy.
    pub(crate) fn retain(
        self,
        reader: &mut DataReader<'_, '_>,
        other: usize,
    ) -> Result<SavedRows, InvalidData> {
        let len = self.initial.len() - reader.0.unread().len();
        let heap = SavedRows::heap(len).saturating_add(other);
        reader
            .0
            .charge_allocation(heap.saturating_sub(self.charged))
            .map_err(|_| InvalidData)?;
        Ok(SavedRows {
            bytes: self.initial[..len].into(),
            catalog: self.catalog,
            clock: self.clock,
            allowance: self.allowance.max(len),
        })
    }
}
