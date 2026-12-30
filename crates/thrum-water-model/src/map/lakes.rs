//! A level survey can place up to 64 independent lakes and the reaches
//! connecting them in one continuous chart. Only the cut moves every tick.
use crate::Bed;
use std::sync::Arc;

/// One immutable node in a multi-lake survey. Heights are rounded once
/// by the authority, before the CPU and GPU compare ordered bits.
#[derive(Clone, Copy, Debug)]
pub struct LakeCut {
    /// One-based slot. Zero leaves the river or dry ground alone.
    pub id: u8,
    /// Lowest connecting pass, flooded strictly above this height.
    pub sill: f32,
    /// Lowest connecting pass of a neighbour sharing this cell.
    pub margin: f32,
    /// Still river or bank height. Negative infinity denotes no river.
    pub river: f32,
}

#[derive(Clone)]
pub(super) struct Lakes {
    cells: Arc<[LakeCut]>,
    changed: u64,
    stages: [f32; 64],
}

impl Lakes {
    pub(super) fn new(cells: Vec<LakeCut>) -> Self {
        Self {
            cells: cells.into(),
            changed: 0,
            stages: [0.; 64],
        }
    }

    pub(super) fn cuts(&self) -> &[LakeCut] {
        &self.cells
    }

    pub(super) fn stages(&self) -> (u64, &[f32; 64]) {
        (self.changed, &self.stages)
    }

    pub(super) fn publish(&mut self, changed: u64, stages: [f32; 64]) -> bool {
        if self.changed == changed && self.stages.map(f32::to_bits) == stages.map(f32::to_bits) {
            return false;
        }
        self.changed = changed;
        self.stages = stages;
        true
    }

    pub(super) fn node(&self, bed: &Bed, i: usize) -> Option<(f64, bool)> {
        let cell = self.cells[i];
        let index = cell.id.checked_sub(1)?;
        if self.changed & (1 << index) == 0 {
            return None;
        }
        let stage = self.stages[usize::from(index)];
        let bed = bed.heights[i];
        let river = f64::from(cell.river);
        if cell.sill < stage {
            Some((f64::from(stage).max(river), true))
        } else if cell.margin < stage {
            Some((f64::from(stage).min(bed - 0.001).max(river), true))
        } else if river.is_finite() {
            Some((river, true))
        } else {
            Some((bed - 1., false))
        }
    }
}
