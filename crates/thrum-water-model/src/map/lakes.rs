//! A level survey can place up to 64 independent lakes and the reaches
//! connecting them in one continuous chart. Only the cut moves every tick.
use super::{BodyKind, Chart, Map, WaterError};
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

impl Map {
    /// Install the immutable cuts once on an isolated single-stage level chart.
    /// # Errors
    /// The table must cover this bed exactly. Each node needs a valid slot
    /// and finite pass heights. A river height may also be negative infinity.
    pub fn install_lakes(&mut self, cells: Vec<LakeCut>) -> Result<(), WaterError> {
        if self.lakes.is_some()
            || !matches!(self.bodies.as_slice(), [body] if matches!(&body.kind,BodyKind::Chart(chart) if chart.ends.is_empty())
        && body.stage.min==0. && body.stage.max==0.)
            || self.rivers.iter().any(|r| r.gauges.len() != 1)
            || cells.len() != self.bed.heights.len()
            || cells.iter().any(|cell| {
                cell.id > 64
                    || !cell.sill.is_finite()
                    || !cell.margin.is_finite()
                    || !(cell.river.is_finite() || cell.river == f32::NEG_INFINITY)
            })
        {
            return Err(WaterError::new(
                "lake stages",
                "expected a single static chart and a valid cut for each bed centre",
            ));
        }
        self.surface_bounds[0] = self.surface_bounds_for([0, cells.len() - 1].into_iter());
        self.lakes = Some(Box::new(Lakes {
            cells: cells.into(),
            changed: 0,
            stages: [0.; 64],
        }));
        Ok(())
    }

    /// The survey shared by every display and rollback of this level.
    #[must_use]
    pub fn lake_cuts(&self) -> Option<&[LakeCut]> {
        self.lakes.as_ref().map(|l| l.cells.as_ref())
    }

    /// Mask and absolute heights of the lakes that differ from the survey.
    #[must_use]
    pub fn lake_stages(&self) -> Option<(u64, &[f32; 64])> {
        self.lakes.as_ref().map(|l| (l.changed, &l.stages))
    }

    /// Publish the complete stage vector, including a rewind back to no edits.
    /// # Errors
    /// A nonempty mask requires a prepared lake survey. All levels must be finite.
    pub fn set_lake_stages(&mut self, changed: u64, stages: [f32; 64]) -> Result<(), WaterError> {
        if changed == 0 && self.lakes.is_none() {
            return Ok(());
        }
        let Some(lakes) = self
            .lakes
            .as_mut()
            .filter(|_| stages.iter().all(|h| h.is_finite()))
        else {
            return Err(WaterError::new(
                "lake stages",
                "expected a survey and finite water heights",
            ));
        };
        if lakes.changed != changed || lakes.stages.map(f32::to_bits) != stages.map(f32::to_bits) {
            lakes.changed = changed;
            lakes.stages = stages;
            self.spatial_revision = self.spatial_revision.wrapping_add(1);
        }
        Ok(())
    }

    fn lake_node(&self, i: usize) -> Option<(f64, bool)> {
        let lakes = self.lakes.as_ref()?;
        let cell = lakes.cells[i];
        let index = cell.id.checked_sub(1)?;
        if lakes.changed & (1 << index) == 0 {
            return None;
        }
        let stage = lakes.stages[usize::from(index)];
        let bed = self.bed.heights[i];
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

    pub(crate) fn lake_level(&self, i: usize, level: f64) -> f64 {
        self.lake_node(i).map_or(level, |node| node.0)
    }

    pub(super) fn contains_chart(&self, chart: &Chart, w: [(usize, f64); 4]) -> bool {
        if self.lakes.is_none() {
            return chart.contains(w);
        }
        w.into_iter()
            .all(|(i, a)| a <= 1e-12 || self.lake_node(i).map_or(chart.footprint[i], |node| node.1))
    }

    pub(super) fn chart_origin(&self, body: usize, i: usize) -> Option<usize> {
        self.lake_node(i)
            .map_or_else(|| self.support[body].origins[i], |node| node.1.then_some(i))
    }
}
