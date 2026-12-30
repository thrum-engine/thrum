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
