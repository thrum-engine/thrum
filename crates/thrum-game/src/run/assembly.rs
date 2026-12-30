//! Assemble one ordered restore before admitting it to the live world.
use crate::{
    Error, Result, definition::restore::Decoder, input::orders::RestorePiece as Piece,
    save::SlotBytes,
};
use std::sync::Arc;
pub(crate) const PIECE_BYTES: usize = 512;

#[derive(Clone, PartialEq)]
pub(crate) struct Assembly {
    name: String,
    slot: String,
    total: usize,
    bytes: SlotBytes,
}

impl Assembly {
    pub(crate) fn admit(
        state: &mut Option<Arc<Self>>,
        piece: &Piece,
        decoder: Decoder,
    ) -> Result<Option<SlotBytes>> {
        let invalid = |why| Error::invalid(&piece.slot, why);
        if piece.total > decoder.max || piece.bytes.len() > PIECE_BYTES {
            return Err(invalid("save exceeds its size limit"));
        }
        let end = piece
            .offset
            .checked_add(piece.bytes.len())
            .filter(|&end| end <= piece.total)
            .ok_or_else(|| invalid("invalid save piece range"))?;
        if piece.offset == 0 {
            *state = Some(Arc::new(Self {
                name: piece.name.clone(),
                slot: piece.slot.clone(),
                total: piece.total,
                bytes: SlotBytes(Vec::new()),
            }));
        }
        let assembly = state
            .as_mut()
            .filter(|current| {
                current.name == piece.name
                    && current.slot == piece.slot
                    && current.total == piece.total
                    && current.bytes.0.len() == piece.offset
            })
            .ok_or_else(|| invalid("save piece does not continue this transfer"))?;
        let assembly = Arc::make_mut(assembly);
        assembly.bytes.0.extend_from_slice(&piece.bytes);
        if end == piece.total {
            let bytes = std::mem::take(&mut assembly.bytes.0);
            *state = None;
            Ok(Some(SlotBytes(bytes)))
        } else {
            Ok(None)
        }
    }

    pub(crate) fn read_image(
        reader: &mut thrum_core::profile::StateReader<'_>,
        decoders: &[Decoder],
    ) -> std::result::Result<Self, thrum_core::profile::StateDecodeError> {
        use crate::data::image::{read_count, read_index, text};
        use thrum_core::profile::StateDecodeError;
        let name = text(reader)?;
        let slot = text(reader)?;
        let max = decoders
            .iter()
            .find(|entry| crate::names::presented(entry.name) == name)
            .ok_or(StateDecodeError::Invalid)?
            .max;
        let total = read_index(reader)?;
        if total > max {
            return Err(StateDecodeError::Limit);
        }
        if total == 0 {
            return Err(StateDecodeError::Invalid);
        }
        let length = read_count::<u8>(reader, total.saturating_sub(1))?;
        let data = reader.read_slice(length)?;
        reader.charge_allocation(
            name.len()
                .checked_add(slot.len())
                .ok_or(StateDecodeError::Limit)?,
        )?;
        Ok(Self {
            name: name.into(),
            slot: slot.into(),
            total,
            bytes: SlotBytes(data.to_vec()),
        })
    }

    pub(crate) fn encode(&self, digest: &mut thrum_core::profile::Digest<'_>) {
        digest.bytes(b"thrum restore");
        self.encode_payload(digest);
    }

    pub(crate) fn encode_payload(&self, digest: &mut thrum_core::profile::Digest<'_>) {
        use thrum_core::profile::StateEncode;
        (self.name.len() as u64).encode(digest);
        digest.bytes(self.name.as_bytes());
        (self.slot.len() as u64).encode(digest);
        digest.bytes(self.slot.as_bytes());
        (self.total as u64).encode(digest);
        (self.bytes.0.len() as u64).encode(digest);
        digest.bytes(&self.bytes.0);
    }
}
