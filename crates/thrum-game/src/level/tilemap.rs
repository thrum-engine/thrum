//! Authored glyphs, coordinates and named places, independent of spawn callbacks.

use crate::{
    Data, Num, Vec2,
    data::{DataReader, DataWriter, InvalidData, schema_id},
    vec2,
};
use std::{fmt, sync::Arc};

/// The column and row of a cell, zero-based from the top left.
///
/// ```
/// use thrum::prelude::*;
/// let _: thrum::Cell = (2, 3);
/// ```
pub type Cell = (u32, u32);

/// A named place at the centre of one or more level cells.
///
/// ```
/// use thrum::Mark;
/// const START: Mark = Mark::new("start");
/// assert_ne!(START, Mark::new("finish"));
/// ```
#[derive(Clone, Copy)]
pub struct Mark {
    id: u128,
    label: Option<&'static str>,
}

impl Mark {
    /// Name a place used by a tileset.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _start = Mark::new("start");
    /// ```
    pub const fn new(name: &'static str) -> Self {
        Self {
            label: Some(name),
            ..Self::from_name(name)
        }
    }

    pub(crate) const fn from_name(name: &str) -> Self {
        Self {
            id: schema_id(name, &[]),
            label: None,
        }
    }
}

impl fmt::Debug for Mark {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        // One of a level file is told by the name that the file has.
        if let Some(label) = self.label {
            write!(out, "{label:?}")
        } else {
            write!(out, "{:032x}", self.id)
        }
    }
}

impl PartialEq for Mark {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Mark {}

impl PartialOrd for Mark {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Mark {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.id.cmp(&other.id)
    }
}

impl Data for Mark {
    const SCHEMA: &'static str = "thrum::Mark";
    const MAX_ENCODED_BYTES: usize = 16;

    fn same_encoding(&self, other: &Self) -> bool {
        self == other
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.id.write(writer);
    }

    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        self.id.dev_read()
    }

    #[cfg(feature = "dev")]
    fn dev_decode(
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result<Self> {
        let id = u128::dev_decode(value, content)?;
        Ok(Self { id, label: None })
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        let id = u128::read(reader)?;
        Ok(Self {
            id,
            label: reader.asset_name(id),
        })
    }
}

/// Rows of glyphs stored in a content record.
///
/// ```
/// use thrum::Tilemap;
/// let map = Tilemap::from_rows([" #", "##"]);
/// assert_eq!(map.cells_with('#').count(), 3);
/// ```
#[derive(Clone, Debug)]
pub struct Tilemap {
    pub(super) key: Option<u128>,
    rows: Arc<[String]>,
    size: Cell,
}

impl Tilemap {
    /// Make a tile map from rows in an authored record or a test fixture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let _map = Tilemap::from_rows(["# ", "##"]);
    /// ```
    ///
    /// # Panics
    /// A map exceeds the 32-bit count of columns or rows.
    pub fn from_rows(rows: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let rows: Arc<[String]> = rows.into_iter().map(Into::into).collect();
        let width = rows
            .iter()
            .map(|row| row.chars().count())
            .max()
            .unwrap_or(0);
        let size = (
            u32::try_from(width).expect("tile width"),
            u32::try_from(rows.len()).expect("tile height"),
        );
        Self {
            key: None,
            rows,
            size,
        }
    }

    /// Width and height in cells, using the widest row.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// assert_eq!(Tilemap::from_rows(["##", "#"]).size(), (2, 2));
    /// ```
    pub const fn size(&self) -> Cell {
        self.size
    }

    /// The authored rows from top to bottom.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let map = Tilemap::from_rows(["top", "bottom"]);
    /// assert_eq!(map.rows().next(), Some("top"));
    /// ```
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &str> {
        self.rows.iter().map(String::as_str)
    }

    /// The glyph at a cell. Missing cells count as space.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// assert_eq!(Tilemap::from_rows(["# "]).glyph_at((0, 0)), '#');
    /// ```
    pub fn glyph_at(&self, (column, row): Cell) -> char {
        self.rows
            .get(row as usize)
            .and_then(|row| row.chars().nth(column as usize))
            .unwrap_or(' ')
    }

    /// Visit authored cells in row order, from left to right.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let map = Tilemap::from_rows(["##"]);
    /// assert_eq!(map.cells().count(), 2);
    /// ```
    pub fn cells(&self) -> impl Iterator<Item = (Cell, char)> + '_ {
        (0..self.size.1).zip(self.rows()).flat_map(|(y, row)| {
            (0..self.size.0)
                .zip(row.chars())
                .map(move |(x, glyph)| ((x, y), glyph))
        })
    }

    /// Visit the cell centres of a glyph with unit tiles and the origin at the bottom left.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let map = Tilemap::from_rows([" #"]);
    /// assert_eq!(map.cells_with('#').next(), Some(vec2(1.5, 0.5)));
    /// ```
    pub fn cells_with(&self, glyph: char) -> impl Iterator<Item = Vec2> + '_ {
        self.cells()
            .filter(move |&(_, found)| found == glyph)
            .map(|(cell, _)| self.centre(cell))
    }

    pub(super) fn centre(&self, (column, row): Cell) -> Vec2 {
        vec2(Num::from(column) + 0.5, Num::from(self.size.1 - row) - 0.5)
    }

    pub(crate) fn bind(&mut self, key: u128) {
        self.key = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::{Cell, Mark, Tilemap};
    use crate::{Data, names::type_name};

    #[test]
    fn level_values_keep_their_recorded_names_and_mark_schema() {
        assert_eq!(type_name::<Cell>(), "(u32, u32)");
        assert_eq!(
            type_name::<(Mark, Tilemap)>(),
            "(thrum::level::tiles::Mark, thrum::level::tiles::Tilemap)"
        );
        assert_eq!(Mark::SCHEMA_ID, 0x43d1_c69a_d102_d5c9_2365_5f22_6116_5a46);
    }
}
