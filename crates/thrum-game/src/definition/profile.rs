//! Typed player profile registration and the ordered, bounded intake buffer.
use crate::data::value::Value;
use std::any::TypeId;
use std::sync::Arc;

use crate::{
    Data, Player, Resource, SaveType, Slot,
    data::{DataReader, DataWriter, InvalidData},
    definition::save::SlotBytes,
    player::Seated,
};

pub(crate) const MAX_PROFILE_TRANSFER: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(crate) struct Spec {
    pub(crate) slot: Slot,
    pub(crate) limit: usize,
    kind: TypeId,
    apply: fn(&mut dyn Value, Player, Option<&SlotBytes>, &crate::content::Catalog),
}
impl Spec {
    pub(crate) fn kind(&self) -> TypeId {
        self.kind
    }
    pub(crate) fn assign(
        &self,
        profiles: &mut dyn Value,
        player: Player,
        bytes: Option<&SlotBytes>,
        catalog: &crate::content::Catalog,
    ) {
        (self.apply)(profiles, player, bytes, catalog);
    }

    pub(crate) fn of<T: Resource + SaveType + Default>(slot: Slot) -> Self {
        Self {
            slot,
            limit: T::MAX_BYTES + crate::definition::save::HEADER_BYTES,
            kind: TypeId::of::<crate::PerPlayer<T>>(),
            apply: |stored, player, bytes, catalog| {
                let (value, _) = super::restore::initial::<T>(bytes, catalog);
                if let Some(profiles) = stored.any_mut().downcast_mut::<crate::PerPlayer<T>>()
                    && let Some(place) = profiles.get_mut(player)
                {
                    *place = value;
                }
            },
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Intake(Seated<Partial>);

#[derive(Clone, Debug, Default, PartialEq)]
struct Partial {
    total: u32,
    chunks: Vec<Arc<[u8]>>,
    received: u32,
}

impl Intake {
    pub(crate) fn offset(&self, seat: usize) -> Option<usize> {
        self.0
            .0
            .get(seat)?
            .as_ref()
            .map(|partial| partial.received as usize)
    }

    pub(crate) fn complete(&mut self, input: &Input, specs: &[Spec]) -> Vec<(usize, Vec<u8>)> {
        if specs.is_empty() {
            return Vec::new();
        }
        let limit = specs
            .iter()
            .map(|spec| spec.limit.saturating_add(4))
            .fold(0_usize, usize::saturating_add)
            .min(MAX_PROFILE_TRANSFER);
        for (seat, slot) in self.0.0.iter_mut().enumerate() {
            let bit = 1 << seat;
            if input.left & bit != 0 {
                *slot = None;
            }
            if input.begin & bit != 0 {
                *slot = Some(Partial::default());
            }
        }
        let mut complete = Vec::new();
        for piece in &input.pieces {
            let index = usize::from(piece.seat);
            let Some(slot) = self.0.0.get_mut(index) else {
                continue;
            };
            let Some(partial) = slot else { continue };
            let Some(end) = piece
                .offset
                .checked_add(u32::try_from(piece.bytes.len()).unwrap_or(u32::MAX))
            else {
                continue;
            };
            if piece.bytes.is_empty()
                || piece.bytes.len() > CHUNK
                || piece.offset != partial.received
                || end > piece.total
                || piece.total as usize > limit
                || (partial.received > 0 && partial.total != piece.total)
            {
                continue;
            }
            partial.total = piece.total;
            partial.chunks.push(Arc::from(piece.bytes.as_slice()));
            partial.received = end;
            if end == piece.total {
                let mut bytes = Vec::with_capacity(end as usize);
                for chunk in &partial.chunks {
                    bytes.extend_from_slice(chunk);
                }
                *slot = None;
                complete.push((index, bytes));
            }
        }
        complete
    }
}

use crate::input::profile::{CHUNK, Input};
impl Resource for Intake {}
impl Data for Intake {
    const SCHEMA: &'static str = "thrum::__internal::profile::Intake";
    const FORMER_SCHEMA: &'static str = "thrum::match::ProfileIntake";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;
    const MAX_ENCODED_BYTES: usize = <Seated<Partial> as Data>::MAX_ENCODED_BYTES;

    fn same_encoding(&self, other: &Self) -> bool {
        self.0.same_encoding(&other.0)
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.0.write(writer);
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        Data::read(reader).map(Self)
    }
}

impl Data for Partial {
    const SCHEMA: &'static str = "thrum::__internal::profile::Partial";
    const FORMER_SCHEMA: &'static str = "thrum::match::ProfilePart";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;
    const MAX_ENCODED_BYTES: usize = MAX_PROFILE_TRANSFER + 15;

    fn same_encoding(&self, other: &Self) -> bool {
        fn bytes(partial: &Partial) -> impl Iterator<Item = &u8> {
            partial.chunks.iter().flat_map(|chunk| chunk.iter())
        }
        self.total == other.total && self.received == other.received && bytes(self).eq(bytes(other))
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.total.write(writer);
        self.received.write(writer);
        for chunk in &self.chunks {
            writer.digest.bytes(chunk);
        }
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        let total = u32::read(reader)?;
        let received = u32::read(reader)?;
        if total as usize > MAX_PROFILE_TRANSFER || (received != 0 && received >= total) {
            return Err(InvalidData);
        }
        reader
            .0
            .charge_allocation(received as usize)
            .map_err(|_| InvalidData)?;
        let bytes = reader
            .0
            .read_slice(received as usize)
            .map_err(|_| InvalidData)?;
        Ok(Self {
            total,
            chunks: bytes.chunks(CHUNK).map(Arc::from).collect(),
            received,
        })
    }
}
