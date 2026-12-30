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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ValueKind {
    Command,
    Offer,
}

/// One command or offer type registered by a rule before a world is built.
#[derive(Clone, Copy)]
pub(crate) struct ValueReader {
    pub(crate) kind: ValueKind,
    pub(crate) id: std::any::TypeId,
    pub(crate) label: &'static str,
    pub(crate) identity: fn(crate::ids::Epoch) -> (u128, &'static str),
    pub(crate) read: ReadValue,
}

impl ValueReader {
    pub(crate) fn of<T: Data>(kind: ValueKind) -> Self {
        Self {
            kind,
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

pub(crate) type ValueReaders =
    std::collections::BTreeMap<(ValueKind, u128), (std::any::TypeId, &'static str, ReadValue)>;

pub(crate) fn registered(
    readers: &ValueReaders,
    content: &dyn super::ImageSource,
    kind: ValueKind,
    schema: u128,
    reader: &mut StateReader<'_>,
) -> Result<super::value::ValueRef, StateDecodeError> {
    let (_, name, read) = readers
        .get(&(kind, schema))
        .ok_or(StateDecodeError::Invalid)?;
    read(reader, content, Some((*name).to_owned()))
}
