//! Project the travelling inventory onto a compact rectangle for
//! both surface queries and rendering.
use super::{
    survey::Strip,
    transit::{Column, Stream},
};
use crate::{Bed, Body, GRAVITY, Row};
use std::sync::Arc;

// Resolve the available specific energy into depth and speed together.
// A subcell convergence can otherwise spend the same head on both.
fn limit(current: &mut [f64; 2], head: f64) {
    let v2 = current[0].powi(2) + current[1].powi(2);
    let allowed = (2. * GRAVITY * head).max(0.);
    if v2 > allowed {
        *current = current.map(|v| v * (allowed / v2).sqrt());
    }
}

/// A compact rectangle of flow over the sill. At arrival, standing
/// water supplies the depth and the channel contributes only discharge.
pub struct SpillPatch {
    /// Basin containing these samples.
    pub body: usize,
    /// Basin on the opposite side of the divide.
    pub upstream: usize,
    /// Highest upstream surface feeding this reach, in metres.
    pub upper: f64,
    /// First bed centre in x/z order.
    pub origin: [usize; 2],
    /// Local row width and height in bed samples.
    pub size: [usize; 2],
    /// Flow depth (m) and discharge per unit width in x/z (m²/s), row major.
    /// Negative depth denotes a drop relative to the upstream pool surface.
    pub columns: Vec<[f64; 3]>,
}

impl SpillPatch {
    fn sample(
        bed: &Bed,
        body: usize,
        upstream: usize,
        level: f64,
        columns: &[Column],
    ) -> Option<Self> {
        if columns.is_empty() {
            return None;
        }
        let width = bed.size[0];
        let mut origin = bed.size;
        let mut end = [0; 2];
        let mut upper = f64::NEG_INFINITY;
        for col in columns {
            let at = [col.cell % width, col.cell / width];
            for axis in 0..2 {
                origin[axis] = origin[axis].min(at[axis]);
                end[axis] = end[axis].max(at[axis] + 1);
            }
            upper = upper.max(col.upper);
        }
        let size = std::array::from_fn(|axis| end[axis] - origin[axis]);
        let mut patch = Self {
            body,
            upstream,
            upper,
            origin,
            size,
            columns: vec![[0.0; 3]; size[0] * size[1]],
        };
        let area = bed.spacing * bed.spacing;
        let mut incident = vec![0.; patch.columns.len()];
        for col in columns {
            let slot = patch.index(col.cell, width).expect("surveyed spill reach");
            let deposited = &mut patch.columns[slot];
            let h = col.volume / area;
            let rate = h * col.speed + col.arrival.abs();
            deposited[0] += h;
            deposited[1] += rate * col.direction[0];
            deposited[2] += rate * col.direction[1];
            if col.arrival != 0. {
                incident[slot] += col.arrival / col.speed;
            }
        }
        // Several streams can plunge into one shallow cell. Mix their
        // momenta over their combined thickness or the standing depth,
        // whichever is greater. The pool already owns this water.
        for (i, (sample, height)) in patch.columns.iter_mut().zip(incident).enumerate() {
            let x = origin[0] + i % size[0];
            let z = origin[1] + i / size[0];
            let ground = bed.heights[z * width + x];
            if height < 0. && sample[0] == 0. {
                // In the feeding pool use the deep branch of specific
                // energy. The drawdown reaches one third of the head
                // at critical flow. Storage stays with the pool.
                let h = (level - ground).max(0.);
                let q2 = sample[1].powi(2) + sample[2].powi(2);
                let (mut low, mut high) = (0., h / 3.);
                for _ in 0..24 {
                    let mid = f64::midpoint(low, high);
                    if 2. * GRAVITY * mid * (h - mid).powi(2) < q2 {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
                sample[0] = -low;
            } else if height > 0. {
                let available = (level - ground).max(0.);
                let scale = (available / height).min(1.);
                sample[1] *= scale;
                sample[2] *= scale;
            }
            if sample[0] > 0. {
                let v2 = (sample[1].powi(2) + sample[2].powi(2)) / sample[0].powi(2);
                let required = sample[0] + v2 / (2. * GRAVITY);
                if required > upper - ground {
                    // Preserve Froude number when the converging columns
                    // fill more than the available head at a grid point.
                    let share = ((upper - ground) / required).max(0.);
                    sample[0] *= share;
                    sample[1] *= share * share.sqrt();
                    sample[2] *= share * share.sqrt();
                }
            }
        }
        Some(patch)
    }

    fn index(&self, cell: usize, width: usize) -> Option<usize> {
        let x = (cell % width).wrapping_sub(self.origin[0]);
        let z = (cell / width).wrapping_sub(self.origin[1]);
        (x < self.size[0] && z < self.size[1]).then(|| z * self.size[0] + x)
    }

    fn column(&self, cell: usize, width: usize) -> [f64; 3] {
        self.index(cell, width).map_or([0.; 3], |i| self.columns[i])
    }
}

#[derive(Default)]
pub(in crate::map) struct Channel {
    pub(super) streams: Vec<Stream>,
    pub(super) patches: [Option<SpillPatch>; 2],
    pub(super) held: [f64; 2],
}

pub(super) struct Landing {
    pub(super) strip: usize,
    pub(super) side: usize,
    pub(super) volume: f64,
    pub(super) head: f64,
}

impl Channel {
    pub(super) fn collect(
        &mut self,
        strips: &[Strip],
        bed: &Bed,
        ids: [usize; 2],
        levels: [f64; 2],
        landed: Vec<Landing>,
        mut columns: [Vec<Column>; 2],
        dt: f64,
    ) {
        self.streams.retain(|stream| stream.volume() > 0.);
        for stream in &self.streams {
            columns[stream.side].extend(stream.columns(
                &strips[stream.strip],
                bed,
                levels[stream.side],
            ));
        }
        for item in landed {
            let strip = &strips[item.strip];
            let path = &strip.paths[item.side];
            let level = levels[item.side];
            let k = super::transit::exposed(path, level, item.head);
            let step = &path[k];
            let rate = item.volume / (bed.spacing * dt);
            let speed = step.speed(item.head);
            let part = if bed.heights[step.neighbour] >= level {
                0.
            } else if bed.heights[step.cell] >= level {
                1.
            } else {
                step.share
            };
            for (cell, weight) in [(step.cell, 1. - part), (step.neighbour, part)] {
                if weight > 0. && speed > 0. && level > bed.heights[cell] {
                    columns[item.side].push(Column {
                        cell,
                        direction: step.direction,
                        volume: 0.,
                        speed,
                        upper: strip.crest + item.head,
                        arrival: rate * weight,
                    });
                }
            }
        }
        self.patches = std::array::from_fn(|i| {
            SpillPatch::sample(bed, ids[i], ids[1 - i], levels[i], &columns[i])
        });
    }

    pub(in crate::map) fn patches(&self) -> impl Iterator<Item = &SpillPatch> {
        self.patches.iter().flatten()
    }

    /// A mixed cell straddles the watershed. Carry the upper surface down
    /// to the moving stream in the adjoining cell. Otherwise a level pool
    /// would stand a cell-wide wall on the slope.
    pub(in crate::map) fn surface(
        &self,
        bed: &Bed,
        bodies: &[Arc<Body>],
        body: usize,
        point: [f64; 2],
        row: &mut Row,
    ) {
        let own = self.patches().find(|p| p.body == body);
        let far = self.patches().find(|p| p.upstream == body);
        if own.is_none() && far.is_none() {
            return;
        }
        let Some(weights) = bed.weights(point) else {
            return;
        };
        let other = far.map_or(row.level, |p| {
            let b = &bodies[p.body];
            b.level + b.stage.value
        });
        let upper = own.map_or(row.level, |p| p.upper);
        let mut ground = 0.;
        let mut depth = 0.;
        let mut toe = 0.;
        let mut flux = [0.; 2];
        let mut drop = 0.;
        let mut approach = [0.; 2];
        let mut moving = 0.;
        for (i, w) in weights {
            let y = bed.heights[i];
            ground += w * y;
            let [d, u, v] = own.map_or([0.; 3], |p| p.column(i, bed.size[0]));
            if d < 0. {
                drop -= w * d;
                moving += w * (row.level - y + d).max(0.);
                approach[0] += w * u;
                approach[1] += w * v;
            } else if d > 0. || u != 0. || v != 0. {
                depth += w * d;
                // Keep the depth of the standing column at the arrival.
                if d == 0. {
                    toe += w * (row.level - y).max(0.);
                }
                flux[0] += w * u;
                flux[1] += w * v;
            } else if let Some(p) = far {
                let [h, x, z] = p.column(i, bed.size[0]);
                if h > 0. {
                    drop += w * (row.level - other.max(y + h)).max(0.);
                    moving += w * h;
                    approach[0] += w * x;
                    approach[1] += w * z;
                }
            }
        }
        let head = if drop > 0. {
            row.level -= drop;
            flux = approach;
            depth = moving;
            drop
        } else {
            if depth > 0. {
                row.level = row.level.max((ground + depth + toe).min(upper));
            }
            depth += toe;
            upper - row.level
        };
        if row.level > ground {
            row.current = flux.map(|q| q / (row.level - ground).max(depth).max(1e-6));
            limit(&mut row.current, head);
        }
    }
}
