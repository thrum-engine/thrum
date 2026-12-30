//! A save can fit its original byte and memory limits yet exceed them if
//! expanded into today's component structs. A row of older materials has no
//! per-shader inputs. Keep its validated bytes with the catalog and clock used
//! to read them, and expand only one row at a time for a consumer.
use crate::data::archive::SavedRows;
use crate::definition::save::read_save_data;
use crate::{Data, Error, Result, Transform2d, Transform3d, data::DataReader};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct KeptRow<N> {
    pub(super) name: u32,
    pub(super) key: u32,
    pub(super) parent: Option<u32>,
    pub(super) disabled: bool,
    pub(super) position: Option<(Option<Transform2d>, Option<Transform3d>)>,
    pub(super) value: N,
}

#[derive(Clone)]
pub(super) enum Rows<N> {
    Values(Vec<KeptRow<N>>),
    Stored(Stored<N>),
}

#[derive(Clone)]
pub(super) struct Stored<N> {
    data: SavedRows,
    family: Vec<(u32, Option<u32>)>,
    field: &'static str,
    read: fn(&mut DataReader<'_, '_>, &'static str) -> Result<KeptRow<N>>,
}

impl<N> Stored<N> {
    fn iter(&self) -> impl Iterator<Item = KeptRow<N>> + '_ {
        self.data.iter(self.family.len(), |reader| {
            (self.read)(reader, self.field).expect("same checked bytes, clock and catalog")
        })
    }
}

impl<N: Data> Rows<N> {
    pub(super) fn read(
        field: &'static str,
        reader: &mut DataReader<'_, '_>,
        count: usize,
        names: usize,
    ) -> Result<Self> {
        let oversized = || Error::invalid(field, "too many kept entities");
        let reserved = SavedRows::reserve::<KeptRow<N>>(
            reader,
            count,
            N::__SURFACE_STORAGE.min(size_of::<N>()),
            size_of::<(u32, Option<u32>)>(),
        )
        .map_err(|_| oversized())?;
        // Cross-field family checks use only the links. A component decoder
        // does not need to run again to find a missing parent or a cycle.
        let mut family = Vec::with_capacity(if reserved.is_some() { count } else { 0 });
        let mut values = Vec::with_capacity(if reserved.is_none() { count } else { 0 });
        for _ in 0..count {
            let row = read_row(reader, field)?;
            if row.name as usize >= names {
                return Err(Error::invalid(field, "a kept entity has no prefab name"));
            }
            if reserved.is_none() {
                values.push(row);
            } else {
                family.push((row.key, row.parent));
            }
        }
        let Some(reserved) = reserved else {
            return Ok(Self::Values(values));
        };
        let data = reserved
            .retain(reader, size_of_val(family.as_slice()))
            .map_err(|_| oversized())?;
        Ok(Self::Stored(Stored {
            data,
            family,
            field,
            read: read_row,
        }))
    }
}

fn read_row<N: Data>(reader: &mut DataReader<'_, '_>, field: &'static str) -> Result<KeptRow<N>> {
    Ok(KeptRow {
        name: read_save_data(reader, field)?,
        key: read_save_data(reader, field)?,
        parent: read_save_data(reader, field)?,
        disabled: read_save_data(reader, field)?,
        position: read_save_data(reader, field)?,
        value: read_save_data(reader, field)?,
    })
}

impl<N> Rows<N> {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Values(rows) => rows.len(),
            Self::Stored(rows) => rows.family.len(),
        }
    }

    pub(super) fn map<M>(self, convert: impl FnMut(KeptRow<N>) -> KeptRow<M>) -> Rows<M> {
        Rows::Values(match self {
            Self::Values(rows) => rows.into_iter().map(convert).collect(),
            Self::Stored(rows) => rows.iter().map(convert).collect(),
        })
    }

    pub(super) fn visit<E>(
        &self,
        mut see: impl FnMut(&KeptRow<N>) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        match self {
            Self::Values(rows) => rows.iter().try_for_each(see),
            Self::Stored(rows) => rows.iter().try_for_each(|row| see(&row)),
        }
    }

    pub(super) fn links(&self, out: &mut Vec<(u32, Option<u32>)>) {
        match self {
            Self::Values(rows) => out.extend(rows.iter().map(|row| (row.key, row.parent))),
            Self::Stored(rows) => out.extend_from_slice(&rows.family),
        }
    }
}

impl<N: fmt::Debug> fmt::Debug for Rows<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Values(rows) => rows.fmt(f),
            Self::Stored(rows) => f.debug_list().entries(rows.iter()).finish(),
        }
    }
}

impl<N: PartialEq> PartialEq for Rows<N> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Values(a), Self::Values(b)) => a == b,
            (Self::Stored(a), Self::Stored(b)) => a.iter().eq(b.iter()),
            (Self::Values(a), Self::Stored(b)) | (Self::Stored(b), Self::Values(a)) => {
                a.len() == b.family.len()
                    && a.iter().zip(b.iter()).all(|(left, right)| *left == right)
            }
        }
    }
}

#[cfg(test)]
mod tests;
