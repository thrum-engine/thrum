//! Lobby state crossing the ordered lane, and its registered scene and setup decoders.
use super::restore::{Decoder, RestoredValue};
use crate::{
    Data, Resource, Result, SaveType, Tick, TickNumber,
    data::{DataReader, DataWriter, InvalidData, value::DecodeValue},
    definition::save::SlotBytes,
    names::registered,
};
use std::{any::TypeId, sync::Arc};
// Lobby-local and never copied per picture. Leaving the scene releases the
// active state; the rollback history can retain cheap references to its bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LobbyCheckpoint {
    bytes: Arc<[u8]>,
    schema: u128,
}

const MAX: usize = 64 * 1024 + crate::definition::save::HEADER_BYTES;

impl Data for LobbyCheckpoint {
    const SCHEMA: &'static str = "thrum::__internal::lobby::LobbyCheckpoint";
    const FORMER_SCHEMA: &'static str = "thrum::LobbyCheckpoint";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;
    const MAX_ENCODED_BYTES: usize = MAX + 20;

    fn same_encoding(&self, other: &Self) -> bool {
        self == other
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.schema.write(writer);
        u32::try_from(self.bytes.len())
            .expect("bounded lobby checkpoint")
            .write(writer);
        writer.digest.bytes(&self.bytes);
    }

    fn read(reader: &mut DataReader<'_, '_>) -> std::result::Result<Self, InvalidData> {
        let schema = u128::read(reader)?;
        let len = usize::try_from(u32::read(reader)?).map_err(|_| InvalidData)?;
        if len > MAX {
            return Err(InvalidData);
        }
        reader.0.charge_allocation(len).map_err(|_| InvalidData)?;
        let bytes = reader.0.read_slice(len).map_err(|_| InvalidData)?;
        Ok(Self {
            schema,
            bytes: Arc::from(bytes),
        })
    }
}

impl Resource for LobbyCheckpoint {}

impl LobbyCheckpoint {
    pub(crate) fn held(&self) -> bool {
        !self.bytes.is_empty()
    }
}

impl LobbyCheckpoint {
    pub(crate) fn validated(bytes: SlotBytes, decoder: Decoder) -> Option<Self> {
        (bytes.0.len() <= MAX).then(|| Self {
            bytes: bytes.0.into(),
            schema: decoder_key(decoder),
        })
    }

    pub(crate) fn matches(&self, decoder: Decoder) -> bool {
        self.schema == decoder_key(decoder)
    }

    pub(crate) fn payload(&self) -> SlotBytes {
        SlotBytes(self.bytes.to_vec())
    }
}
type Choose = dyn Fn(&RestoredValue) -> Result<crate::data::value::ValueRef> + Send + Sync;

pub(crate) struct Selector {
    pub(crate) name: &'static str,
    pub(crate) scene: TypeId,
    named: bool,
    choose: Box<Choose>,
}

impl Selector {
    pub(crate) fn new<T, S, F>(function: F) -> Self
    where
        T: SaveType,
        S: crate::SceneType,
        F: Fn(&T) -> S + Send + Sync + 'static,
    {
        Self {
            name: registered::<F>(),
            scene: TypeId::of::<S>(),
            named: crate::rule::RuleIdentity::of::<F>().id().is_some(),
            choose: Box::new(move |save| {
                let typed = save.downcast_ref::<T>().ok_or_else(|| {
                    crate::Error::invalid(
                        "Continue",
                        "checkpoint type differs from its scene selector",
                    )
                })?;
                Ok(Arc::new(function(typed)))
            }),
        }
    }
    pub(crate) fn named(&self) -> bool {
        self.named
    }
    pub(crate) fn pick(&self, save: &RestoredValue) -> Result<crate::data::value::ValueRef> {
        (self.choose)(save)
    }
}
fn decoder_key(decoder: Decoder) -> u128 {
    crate::data::schema_id(&crate::names::presented(decoder.name), &[])
}

pub(crate) fn lobby_tick(tick: u64, rate: u32) -> Tick {
    Tick {
        number: TickNumber(tick),
        rate,
        scene_entered: TickNumber(tick),
        phase_time: crate::Seconds::ZERO,
    }
}
#[derive(Clone, Copy)]
pub(crate) struct SetupWire {
    pub(crate) kind: TypeId,
    pub(crate) name: &'static str,
    pub(crate) decode: DecodeValue,
    pub(crate) schema: u128,
}

impl SetupWire {
    pub(crate) fn of<T: Resource>() -> Self {
        Self {
            kind: TypeId::of::<T>(),
            name: registered::<T>(),
            schema: T::SCHEMA_ID,
            decode: crate::data::value::decode::<T>,
        }
    }
}
