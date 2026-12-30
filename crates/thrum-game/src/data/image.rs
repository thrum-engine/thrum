//! Portable world-image primitives shared by the independent group decoders.
use crate::Data;
use thrum_core::profile::{StateDecode, StateDecodeError, StateReader};
pub(crate) fn read_data<T: Data>(reader: &mut StateReader<'_>) -> Result<T, StateDecodeError> {
    T::read(&mut crate::data::DataReader::new(reader)).map_err(|_| StateDecodeError::Invalid)
}

pub(crate) fn read_index(reader: &mut StateReader<'_>) -> Result<usize, StateDecodeError> {
    usize::try_from(u64::decode(reader)?).map_err(|_| StateDecodeError::Limit)
}

pub(crate) fn read_count<T>(
    reader: &mut StateReader<'_>,
    limit: usize,
) -> Result<usize, StateDecodeError> {
    let count = read_index(reader)?;
    if count > limit {
        return Err(StateDecodeError::Limit);
    }
    reader.charge_allocation(
        count
            .checked_mul(size_of::<T>())
            .ok_or(StateDecodeError::Limit)?,
    )?;
    Ok(count)
}

pub(crate) fn text<'a>(reader: &mut StateReader<'a>) -> Result<&'a str, StateDecodeError> {
    let count = read_index(reader)?;
    std::str::from_utf8(reader.read_slice(count)?).map_err(|_| StateDecodeError::Invalid)
}

pub(crate) type ReadValue = fn(
    &mut StateReader<'_>,
    &dyn super::ImageSource,
    Option<String>,
) -> Result<super::value::ValueRef, StateDecodeError>;

pub(crate) fn read_value<T: Data>(
    reader: &mut StateReader<'_>,
    content: &dyn super::ImageSource,
    owner: Option<String>,
) -> Result<super::value::ValueRef, StateDecodeError> {
    reader.charge_allocation(size_of::<T>())?;
    let value = T::read(&mut crate::data::DataReader::checking_for(
        reader, content, owner,
    ))
    .map_err(|_| StateDecodeError::Invalid)?;
    Ok(std::sync::Arc::new(value))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ValueKind {
    Command,
    Offer,
}

/// One command or offer type registered by a rule before a world is built.
#[derive(Clone, Copy)]
pub(crate) struct ValueReader {
    pub(crate) id: std::any::TypeId,
    pub(crate) label: &'static str,
    identity: fn(crate::ids::Epoch) -> (u128, &'static str),
    read: ReadValue,
}

impl ValueReader {
    pub(crate) fn of<T: Data>() -> Self {
        Self {
            id: std::any::TypeId::of::<T>(),
            label: T::SCHEMA,
            identity: |epoch| {
                epoch.choose(
                    (T::SCHEMA_ID, T::SCHEMA),
                    (T::FORMER_SCHEMA_ID, T::FORMER_SCHEMA),
                )
            },
            read: read_value::<T>,
        }
    }
}

struct Registered {
    id: std::any::TypeId,
    name: &'static str,
    read: ReadValue,
}

/// An image carries only a kind and a schema. Repeated readers of the same
/// type share one entry. Choosing among different types at read time would
/// change which rule consumes a paused command or an open offer.
pub(crate) struct ValueReaders(std::collections::BTreeMap<(ValueKind, u128), Registered>);

impl ValueReaders {
    pub(crate) fn compile<'a>(
        epoch: crate::ids::Epoch,
        commands: impl Iterator<Item = &'a ValueReader>,
        offers: impl Iterator<Item = &'a ValueReader>,
    ) -> crate::Result<Self> {
        use std::collections::btree_map::Entry;
        let mut table = std::collections::BTreeMap::new();
        let commands = commands.map(|r| (ValueKind::Command, r));
        let offers = offers.map(|r| (ValueKind::Offer, r));
        for (kind, reader) in commands.chain(offers) {
            let (schema, name) = (reader.identity)(epoch);
            match table.entry((kind, schema)) {
                Entry::Vacant(slot) => {
                    slot.insert(Registered {
                        id: reader.id,
                        name,
                        read: reader.read,
                    });
                }
                Entry::Occupied(slot) if slot.get().id == reader.id => {}
                Entry::Occupied(_) => {
                    return Err(crate::Error::invalid(
                        name,
                        format!(
                            "two {kind:?} types have the same world image schema. Give them distinct names or modules."
                        ),
                    ));
                }
            }
        }
        Ok(Self(table))
    }

    pub(crate) fn offer(&self, schema: u128) -> Option<(std::any::TypeId, &'static str)> {
        self.0
            .get(&(ValueKind::Offer, schema))
            .map(|reader| (reader.id, reader.name))
    }

    pub(crate) fn offers(&self) -> impl Iterator<Item = (u128, &'static str)> + '_ {
        self.0.iter().filter_map(|(&(kind, schema), reader)| {
            (kind == ValueKind::Offer).then_some((schema, reader.name))
        })
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn keys(&self) -> impl ExactSizeIterator<Item = &(ValueKind, u128)> {
        self.0.keys()
    }
}

pub(crate) fn registered(
    readers: &ValueReaders,
    content: &dyn super::ImageSource,
    kind: ValueKind,
    schema: u128,
    reader: &mut StateReader<'_>,
) -> Result<super::value::ValueRef, StateDecodeError> {
    let entry = readers
        .0
        .get(&(kind, schema))
        .ok_or(StateDecodeError::Invalid)?;
    (entry.read)(reader, content, Some(entry.name.to_owned()))
}
