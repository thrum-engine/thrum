//! A validated graph of the saved prefab rows. Instantiation belongs to the rule barrier.
use crate::{Error, Result, Transform2d, Transform3d};
use std::collections::{BTreeMap, BTreeSet};
#[doc(hidden)]
#[derive(Default)]
/// Prepared kept-entity data for one restore.
/// ```
/// let _restore = thrum::__derive::Respawn::default();
/// ```
pub struct Respawn {
    names: BTreeSet<String>,
    rows: Vec<SpawnRow>,
}
pub(crate) struct SpawnRow {
    pub(crate) name: String,
    pub(crate) key: u32,
    pub(crate) parent: Option<u32>,
    pub(crate) disabled: bool,
    pub(crate) position: Option<(Option<Transform2d>, Option<Transform3d>)>,
    pub(crate) fields: Vec<Box<dyn crate::prefab::Field>>,
}

/// Resolve one graph across all Kept fields. An omitted parent leaves the saved world pose
/// in force. Walk with an explicit stack so a long chain cannot exhaust the call stack.
fn spawn_order(rows: &[(u32, Option<u32>)]) -> Result<Vec<usize>> {
    #[derive(Copy, Clone, PartialEq, Eq)]
    enum Visit {
        New,
        OnPath,
        Done,
    }
    let mut keys = BTreeMap::new();
    for (index, &(key, _)) in rows.iter().enumerate() {
        if keys.insert(key, index).is_some() {
            return Err(Error::invalid(
                "kept entities",
                "an entity is kept in more than one field",
            ));
        }
    }
    let mut order = Vec::with_capacity(rows.len());
    let mut path = Vec::new();
    let mut visiting = vec![Visit::New; rows.len()];
    for index in 0..rows.len() {
        let mut next = index;
        while visiting[next] != Visit::Done {
            if visiting[next] == Visit::OnPath {
                return Err(Error::invalid(
                    "kept entities",
                    "kept parent chain contains a cycle",
                ));
            }
            visiting[next] = Visit::OnPath;
            path.push(next);
            let Some(&parent) = rows[next].1.and_then(|key| keys.get(&key)) else {
                break;
            };
            next = parent;
        }
        while let Some(done) = path.pop() {
            visiting[done] = Visit::Done;
            order.push(done);
        }
    }
    Ok(order)
}

impl Respawn {
    #[doc(hidden)]
    /// Validate every field together before admitting a checkpoint.
    ///
    /// ```
    /// thrum::__derive::Respawn::__check(&[(2, Some(1)), (1, None)]).unwrap();
    /// ```
    pub fn __check(links: &[(u32, Option<u32>)]) -> Result {
        spawn_order(links).map(drop)
    }

    pub(crate) fn remember(&mut self, names: &[String]) {
        self.names.extend(names.iter().cloned());
    }

    pub(crate) fn append(&mut self, row: SpawnRow) {
        self.rows.push(row);
    }

    pub(crate) fn prefabs(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    pub(crate) fn ordered(&self) -> Result<impl Iterator<Item = &SpawnRow>> {
        let links = self
            .rows
            .iter()
            .map(|row| (row.key, row.parent))
            .collect::<Vec<_>>();
        let order = spawn_order(&links)?;
        Ok(order.into_iter().map(|index| &self.rows[index]))
    }
}
