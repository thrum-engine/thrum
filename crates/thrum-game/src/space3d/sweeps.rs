//! Candidate bodies for repeated sweeps in one immutable space loan.
//! A one-off sweep does no index work. Later sweeps share a closed box
//! per body, enclosing every leg of its actual path, in either view.

use std::sync::{
    OnceLock,
    atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
};

use smallvec::SmallVec;
use thrum_core::profile::StateEncode;
use thrum_sim3d::{BoundsIndex, DOMAIN_BOUND, SweepGap, Vector3};

use super::coordinates::point;
use crate::{Num, Vec3, space::trajectory::Path};

#[derive(Default)]
pub(super) struct Sweeps {
    current: View,
    start: View,
}

#[derive(Default)]
struct View {
    asked: AtomicBool,
    index: OnceLock<Box<BoundsIndex>>,
    // A caller can meter this view without sharing counters with another loan.
    work: Option<Box<Work>>,
}

impl Sweeps {
    /// Return row positions in spawn order. This also keeps which input
    /// is refused first independent of traversal order and worker timing.
    pub(super) fn candidates(
        &self,
        start: bool,
        count: usize,
        query: Option<(&Path<Vec3>, Num)>,
        body: impl Fn(usize) -> (Path<Vec3>, Num),
    ) -> impl Iterator<Item = usize> {
        let view = if start { &self.start } else { &self.current };
        let mut positions = SmallVec::<[usize; 16]>::new();
        let mut all = 0..count;
        if count > 8
            && let Some((path, reach)) = query
            && (view.asked.load(Relaxed) || view.asked.swap(true, Relaxed))
            && let Some([min, max]) = bounds(path, reach)
        {
            let index = view.index.get_or_init(|| {
                let mut index = BoundsIndex::default();
                index.build((0..count).map(|row| {
                    let (path, reach) = body(row);
                    bounds(&path, reach).unwrap_or_else(domain)
                }));
                if let Some(report) = &view.work {
                    report.indexed.fetch_add(count, Relaxed);
                }
                Box::new(index)
            });
            let work = index.visit(min, max, |row, _| positions.push(row));
            if let Some(report) = &view.work {
                report.boxes.fetch_add(work.boxes_examined, Relaxed);
                report.pairs.fetch_add(work.pair_tests, Relaxed);
            }
            if positions.len() == count {
                positions.clear();
            } else {
                positions.sort_unstable();
                all = 0..0;
            }
        }
        if let Some(report) = &view.work {
            report
                .offered
                .fetch_add(all.len() + positions.len(), Relaxed);
        }
        all.chain(positions)
    }
}

/// A path near the simulation boundary might owe an error from the exact
/// sweep even when its box misses. Always keep it for the original checks.
fn domain() -> [Vector3; 2] {
    let edge = Num::from(DOMAIN_BOUND).0;
    let high = Vector3::new(edge, edge, edge);
    [Vector3::ZERO - high, high]
}

/// A swept solid has its current orientation for the entire query. Its
/// reach includes the offsets of all parts from this path's centre.
fn bounds(path: &Path<Vec3>, reach: Num) -> Option<[Vector3; 2]> {
    if !reach.0.is_finite() || reach < 0 {
        return None;
    }
    let mut low = path.start;
    let mut high = path.start;
    for waypoint in path.waypoints() {
        let p = waypoint.position;
        if ![p.x, p.y, p.z].iter().all(|v| v.0.is_finite()) {
            return None;
        }
        low.x = low.x.min(p.x);
        low.y = low.y.min(p.y);
        low.z = low.z.min(p.z);
        high.x = high.x.max(p.x);
        high.y = high.y.max(p.y);
        high.z = high.z.max(p.z);
    }
    // As in the shape tree, allow contact tolerance and endpoint rounding.
    let gap = SweepGap::Tolerance.units();
    let radius = reach.0 + gap + gap;
    let margin = Vector3::new(radius, radius, radius);
    let min = point(low) - margin;
    let max = point(high) + margin;
    let edge = Num::from(DOMAIN_BOUND).0;
    [min.x, min.y, min.z, max.x, max.y, max.z]
        .iter()
        .all(|v| v.abs() < edge)
        .then_some([min, max])
}

#[derive(Default)]
struct Work {
    indexed: AtomicUsize,
    boxes: AtomicUsize,
    pairs: AtomicUsize,
    offered: AtomicUsize,
}

#[cfg(test)]
mod tests;
