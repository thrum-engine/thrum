//! Route each strip over the receiving slope until it reaches standing
//! water. The short reach is quasi-steady at the current pair of levels.
use super::{Bed, GRAVITY, Map, discharge};
use crate::Row;

struct Step {
    cell: usize,
    direction: [f64; 2],
}

pub(super) struct Strip {
    pub(super) crest: f64,
    paths: [Vec<Step>; 2],
}

impl Strip {
    pub(super) fn survey(bed: &Bed, sill: f64, faces: [usize; 2], sides: &[bool]) -> Self {
        let paths = std::array::from_fn(|side| {
            let mut here = faces[side];
            let mut from = faces[1 - side];
            let mut run = Vec::new();
            loop {
                let [x, z] = bed.point(here);
                let [prev_x, prev_z] = bed.point(from);
                let length = (x - prev_x).hypot(z - prev_z);
                run.push(Step {
                    cell: here,
                    direction: [(x - prev_x) / length, (z - prev_z) / length],
                });
                let slope = |&i: &usize| {
                    let [u, v] = bed.point(i);
                    (bed.heights[here] - bed.heights[i]) / (x - u).hypot(z - v)
                };
                let Some(next) = bed
                    .adjacent(here)
                    .filter(|&i| sides[i] == sides[here] && bed.heights[i] < bed.heights[here])
                    .max_by(|a, b| slope(a).total_cmp(&slope(b)))
                else {
                    break;
                };
                from = here;
                here = next;
            }
            run
        });
        Self { crest: sill, paths }
    }
}

/// A compact rectangle of flow over the sill. Dry cells have zero depth.
pub struct SpillPatch {
    /// Basin receiving the discharge in this sample.
    pub body: usize,
    /// Upstream surface at the shared edge, in metres.
    pub upper: f64,
    /// First bed centre in x/z order.
    pub origin: [usize; 2],
    /// Local row width and height in bed samples.
    pub size: [usize; 2],
    /// Flow depth (m) and discharge per unit width in x/z (m²/s), row major.
    pub columns: Vec<[f64; 3]>,
}

impl SpillPatch {
    pub(super) fn sample(map: &Map, ids: [usize; 2], strips: &[Strip]) -> Self {
        let [a, b] = ids.map(|id| map.bodies[id].level + map.bodies[id].stage.value);
        let side = usize::from(a > b);
        let (high, low) = (a.max(b), a.min(b));
        let bed = &map.bed;
        let width = bed.size[0];
        let open = &strips[..strips.partition_point(|strip| strip.crest < high && high > low)];
        let mut origin = bed.size;
        let mut end = [0; 2];
        for strip in open {
            for step in &strip.paths[side] {
                let [x, z] = [step.cell % width, step.cell / width];
                origin = [origin[0].min(x), origin[1].min(z)];
                end = [end[0].max(x + 1), end[1].max(z + 1)];
            }
        }
        let size = std::array::from_fn(|axis| end[axis].saturating_sub(origin[axis]));
        let mut patch = Self {
            body: ids[side],
            upper: high,
            origin,
            size,
            columns: vec![[0.0; 3]; size[0] * size[1]],
        };
        for strip in open {
            let head = high - strip.crest;
            let flux = discharge(head, low - strip.crest);
            for (index, step) in strip.paths[side].iter().enumerate() {
                let base = bed.heights[step.cell];
                if high <= base {
                    break;
                }
                let fall = (strip.crest - base).max(0.0);
                let critical = head * (2.0 / 3.0);
                // The first shared edge meets the full upper surface.
                // Downstream, gravity trades potential for speed and
                // continuity gives the corresponding thinning sheet.
                let speed = (GRAVITY * (critical + 2.0 * fall)).sqrt();
                let depth = if index == 0 {
                    high - base
                } else {
                    flux / speed
                };
                let slot = patch.index(step.cell, width).expect("surveyed spill reach");
                let col = &mut patch.columns[slot];
                col[0] = (col[0] + depth).min(high - base);
                col[1] += flux * step.direction[0];
                col[2] += flux * step.direction[1];
                if base + depth <= low {
                    break;
                }
            }
        }
        patch
    }

    fn index(&self, cell: usize, width: usize) -> Option<usize> {
        let x = (cell % width).wrapping_sub(self.origin[0]);
        let z = (cell / width).wrapping_sub(self.origin[1]);
        (x < self.size[0] && z < self.size[1]).then(|| z * self.size[0] + x)
    }

    pub(in crate::map) fn row(&self, bed: &Bed, point: [f64; 2], row: &mut Row) {
        let Some(weights) = bed.weights(point) else {
            return;
        };
        let mut depth = 0.0;
        let mut ground = 0.0;
        let mut flux = [0.0; 2];
        for (i, w) in weights {
            ground += bed.heights[i] * w;
            if let Some(slot) = self.index(i, bed.size[0]) {
                let col = self.columns[slot];
                depth += col[0] * w;
                flux[0] += col[1] * w;
                flux[1] += col[2] * w;
            }
        }
        if depth > 0.0 {
            row.level = row.level.max(ground + depth).min(self.upper);
            row.current = flux.map(|q| q / (row.level - ground).max(1e-6));
        }
    }
}
