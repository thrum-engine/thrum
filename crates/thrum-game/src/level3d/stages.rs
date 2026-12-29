//! A lake's level is a small part of the world. The survey is immutable.
//! The ordinal in the survey is independent of terrain and river piece numbers.
use std::{cmp::Reverse, collections::BinaryHeap};

pub(super) const MAX_LAKES: usize = 64;

/// A stage is already a rounded Num. Comparing ordered bits keeps equal
/// saddles dry even on a GPU that rounds arithmetic differently.
pub(super) fn rank(metres: f32) -> u32 {
    let bits = if metres == 0.0 { 0 } else { metres.to_bits() };
    if bits >> 31 == 0 {
        bits | (1 << 31)
    } else {
        !bits
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LakeCell {
    /// One-based slot. Zero leaves the river chart untouched.
    pub(crate) id: u8,
    pub(crate) sill: f32,
    pub(crate) margin: f32,
    pub(crate) river: f32,
}

impl Default for LakeCell {
    fn default() -> Self {
        Self {
            id: 0,
            sill: f32::MAX,
            margin: f32::MAX,
            river: f32::NEG_INFINITY,
        }
    }
}

pub(super) struct Basin {
    pub(super) lowest: usize,
    pub(super) level: f64,
    pub(super) brim: f64,
}

/// The survey publishes its cuts as values. It keeps ownership of the
/// triangle neighbourhood and the banks of each river.
pub(super) struct Bed<'a> {
    pub(super) ground: &'a [f64],
    pub(super) lakes: &'a [Basin],
    pub(super) owners: &'a [u8],
    pub(super) bank: &'a [Option<f64>],
    pub(super) river: &'a [Option<f64>],
}

/// One minimax flood over triangle edges. Never cross an existing lake
/// from another seed. Equal passes are settled in recipe order. Dry support
/// includes the other diagonal of a cell so either triangle can be sampled.
pub(super) fn survey<A: Iterator<Item = usize>, B: Iterator<Item = usize>>(
    land: &Bed<'_>,
    beside: impl Fn(usize) -> A,
    around: impl Fn(usize) -> B,
    rounded: impl Fn(f64) -> f32,
) -> Vec<LakeCell> {
    if land.lakes.is_empty() {
        return Vec::new();
    }
    let mut cells = vec![LakeCell::default(); land.ground.len()];
    let ground = |at: usize| rounded(land.ground[at]);
    let mut open = BinaryHeap::new();
    for (index, basin) in land.lakes.iter().enumerate() {
        let id = u8::try_from(index + 1).expect("lake limit");
        let at = basin.lowest;
        cells[at].id = id;
        cells[at].sill = ground(at);
        open.push(Reverse((rank(cells[at].sill), id, at)));
    }
    while let Some(Reverse((key, id, here))) = open.pop() {
        if rank(cells[here].sill) != key || cells[here].id != id {
            continue;
        }
        let basin = &land.lakes[usize::from(id) - 1];
        for at in beside(here) {
            if land.owners[at] != 0 && land.owners[at] != id {
                continue;
            }
            let sill = cells[here].sill.max(ground(at));
            if f64::from(sill) >= basin.brim || rank(sill) >= rank(cells[at].sill) {
                continue;
            }
            cells[at].id = id;
            cells[at].sill = sill;
            open.push(Reverse((rank(sill), id, at)));
        }
    }
    for here in 0..cells.len() {
        let mut cell = cells[here];
        let mut river = land.river[here];
        let mut nearest = cell.id;
        for at in around(here) {
            let next = cells[at];
            if (cell.id == 0 || cell.id == next.id) && next.sill < cell.margin {
                cell.margin = next.sill;
                nearest = next.id;
            }
            if land.river[here].is_none()
                && let Some(height) = land.river[at]
            {
                let bank = land.bank[here]
                    .unwrap_or(height)
                    .min(land.ground[here] - 0.001);
                river = Some(river.map_or(bank, |current| current.max(bank)));
            }
        }
        cell.id = nearest;
        if let Some(height) = river {
            cell.river = rounded(height);
        }
        cells[here] = cell;
    }
    cells
}
