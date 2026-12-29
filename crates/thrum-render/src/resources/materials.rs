//! Collect a picture's material edits in the space reserved for the table.
//! Every mutable row borrow names a candidate. The last writer to a row wins.

use crate::abi::MaterialRecord;

/// The material table for one picture. Each slot holds what the preceding
/// picture left there, including any dress applied for another eye.
pub struct MaterialRows<'a> {
    rows: &'a mut [MaterialRecord],
    changes: &'a mut MaterialChanges,
}

impl<'a> MaterialRows<'a> {
    /// Whether this picture starts a new table or retries an interrupted upload.
    /// Restore every row the source manages when this is true.
    pub fn needs_full_refresh(&self) -> bool {
        self.changes.full
    }

    /// Edit one material. A row outside the declared capacity returns `None`.
    /// Several edits of the same row cost a single comparison with the device copy.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut MaterialRecord> {
        let row = self.rows.get_mut(index)?;
        if !self.changes.full && !self.changes.marked[index] {
            self.changes.marked[index] = true;
            self.changes.indices.push(index);
        }
        Some(row)
    }

    /// A slice writer can touch any row, so its entire result must be checked.
    pub(crate) fn into_slice(self) -> &'a mut [MaterialRecord] {
        self.changes.full = true;
        self.rows
    }
}

pub(crate) struct MaterialChanges {
    full: bool,
    marked: Vec<bool>,
    indices: Vec<usize>,
}

impl MaterialChanges {
    pub(crate) fn new(count: usize) -> Self {
        Self {
            full: true,
            marked: vec![false; count],
            indices: Vec::with_capacity(count),
        }
    }

    /// The returned indices are unique and ascending so neighbours share a write.
    pub(crate) fn collect(
        &mut self,
        rows: &mut [MaterialRecord],
        recover: bool,
        sample: impl FnOnce(MaterialRows<'_>),
        mut changed: impl FnMut(usize, &mut MaterialRecord) -> bool,
    ) -> &[usize] {
        self.full |= recover;
        self.indices.clear();
        sample(MaterialRows {
            rows,
            changes: self,
        });
        if self.full {
            self.indices.clear();
            self.indices.extend(0..rows.len());
        }
        self.indices.retain(|&index| {
            self.marked[index] = false;
            changed(index, &mut rows[index])
        });
        self.full = false;
        self.indices.sort_unstable();
        &self.indices
    }
}

#[cfg(test)]
mod tests {
    use super::{MaterialChanges, MaterialRecord};

    #[test]
    fn unchanged_eyes_need_no_material_comparisons() {
        let mut table = vec![MaterialRecord::default(); 8192];
        let mut changes = MaterialChanges::new(table.len());
        let mut seen = 0;
        changes.collect(
            &mut table,
            false,
            |rows| assert!(rows.needs_full_refresh()),
            |_, _| {
                seen += 1;
                false
            },
        );
        assert_eq!(seen, table.len());
        seen = 0;
        for _ in 0..4 {
            changes.collect(
                &mut table,
                false,
                |rows| assert!(!rows.needs_full_refresh()),
                |_, _| {
                    seen += 1;
                    false
                },
            );
        }
        assert_eq!(seen, 0);
    }

    #[test]
    fn edits_are_unique_and_bounded_until_a_retry_or_slice_writer() {
        let mut table = [MaterialRecord::default(); 6];
        let mut changes = MaterialChanges::new(table.len());
        changes.collect(&mut table, false, |_| {}, |_, _| false);
        for _ in 0..2 {
            let mut visits = 0;
            let changed = changes.collect(
                &mut table,
                false,
                |mut rows| {
                    assert!(rows.get_mut(6).is_none());
                    for index in [4, 1, 0, 4, 4, 5, 0, 4, 4] {
                        rows.get_mut(index).unwrap().base_rgba[0] = 0.25;
                    }
                },
                |index, _| {
                    visits += 1;
                    index != 1
                },
            );
            assert_eq!(visits, 4);
            assert_eq!(changed, [0, 4, 5]);
        }
        for retry in [true, false] {
            let checked = changes.collect(
                &mut table,
                retry,
                |rows| {
                    assert_eq!(rows.needs_full_refresh(), retry);
                    if !retry {
                        rows.into_slice()[2].base_rgba[0] = 0.5;
                    }
                },
                |_, _| true,
            );
            assert_eq!(checked, [0, 1, 2, 3, 4, 5]);
        }
    }
}
