//! A river's flow samples and its gauge. A river is solved once for each flow
//! sample; each sample records its gauge level. Every chart row of the river (level, current,
//! loss and flow gains) is the mix, linear in the gauge, of the two samples whose gauge levels
//! bracket it, in every cell both samples wet. Between two samples a cell the upper wets and the
//! lower leaves dry holds water only from its prepared wetting gauge: below it the cell has no
//! water, wave support or shore margin and its level lies under its bed; from it the cell's level
//! runs linearly from its bed to the upper sample's, and its current, loss and gains from nothing
//! to the upper sample's. The gauge is the source body's level, its stage included, where the
//! river has one, and the river's own stage where it has none; every chart of a river takes the
//! same gauge. A source body is a sea, a basin or another river's chart: a chart's level is its
//! own at the place the river leaves it, so a river below follows the river above through the
//! one map. A river with one sample answers as a chart always did.
use crate::Stage;
use crate::fall::{Fall, FallSegment, PathPoint};

/// One flow sample of a chart, on the map bed's lattice, row-major.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowSample {
    /// Level at each bed centre; under the bed wherever the sample leaves the cell dry.
    pub levels: Vec<f64>,
    /// Current at each bed centre; none in a dry cell.
    pub currents: Vec<[f64; 2]>,
    /// The power that breaks the surface, watts for each square metre.
    pub loss: Vec<f64>,
    /// A gain for each flow band.
    pub gains: Vec<[f64; 2]>,
}

/// One chart body's flow samples, in the river's gauge order.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartSamples {
    /// The chart's body. Its declared grids are the first sample's, and its stage is zero.
    pub body: usize,
    /// One for each of the river's gauge levels.
    pub samples: Vec<FlowSample>,
    /// For each pair of neighbouring samples, the gauge at which each cell first holds water on
    /// the way from the lower to the upper; none where the lower sample wets the cell or the
    /// upper leaves it dry.
    pub wetting: Vec<Vec<Option<f64>>>,
}

/// What a river's gauge reads.
#[derive(Clone, Copy, Debug)]
pub enum Gauge {
    /// A source body's level, its stage included: a sea or a basin declared before the charts.
    Body(usize),
    /// A source body that is a chart: its own level, before its joins, at the place this river
    /// leaves it. The chart is another river's, already in the map, or a chart with no river,
    /// whose stage then adds to its level; it cannot be one of this river's own.
    Chart {
        /// The chart's body.
        body: usize,
        /// World x/z of a place in the chart's footprint, at this river's source end.
        place: [f64; 2],
    },
    /// The river's own stage, for a river fed by springs.
    Stage(Stage),
}

/// A river's charts and the gauge levels of its samples.
#[derive(Clone, Debug)]
pub struct River {
    /// Diagnostic name.
    pub name: String,
    /// Each sample's gauge level, rising.
    pub gauges: Vec<f64>,
    /// What the gauge reads.
    pub gauge: Gauge,
    /// Every chart of the river.
    pub charts: Vec<ChartSamples>,
}

/// One cell's mixed row.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Mixed {
    pub(crate) level: f64,
    pub(crate) current: [f64; 2],
    pub(crate) loss: f64,
    pub(crate) gains: [f64; 2],
}

/// Where a gauge lies among a river's samples: the lower sample and the weight of the upper.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bracket {
    pub(crate) lower: usize,
    pub(crate) weight: f64,
    pub(crate) gauge: f64,
}

pub(crate) fn bracket(gauges: &[f64], g: f64) -> Bracket {
    let last = gauges.len() - 1;
    let g = g.clamp(gauges[0], gauges[last]);
    if last == 0 {
        return Bracket {
            lower: 0,
            weight: 0.0,
            gauge: g,
        };
    }
    let lower = gauges[..last]
        .iter()
        .rposition(|&a| a <= g)
        .unwrap_or(0)
        .min(last - 1);
    let (a, b) = (gauges[lower], gauges[lower + 1]);
    Bracket {
        lower,
        weight: ((g - a) / (b - a)).clamp(0.0, 1.0),
        gauge: g,
    }
}

impl ChartSamples {
    /// The mixed row at cell `i` whose bed is `bed`.
    pub(crate) fn cell(&self, gauges: &[f64], at: Bracket, i: usize, bed: f64) -> Mixed {
        let a = &self.samples[at.lower];
        if self.samples.len() == 1 {
            return Mixed {
                level: a.levels[i],
                current: a.currents[i],
                loss: a.loss[i],
                gains: a.gains[i],
            };
        }
        let b = &self.samples[at.lower + 1];
        let lerp = |x: f64, y: f64, w: f64| x * (1.0 - w) + y * w;
        let (wet_a, wet_b) = (a.levels[i] > bed, b.levels[i] > bed);
        if wet_a || !wet_b {
            let w = at.weight;
            return Mixed {
                level: lerp(a.levels[i], b.levels[i], w),
                current: std::array::from_fn(|k| lerp(a.currents[i][k], b.currents[i][k], w)),
                loss: lerp(a.loss[i], b.loss[i], w),
                gains: std::array::from_fn(|k| lerp(a.gains[i][k], b.gains[i][k], w)),
            };
        }
        let (ga, gb) = (gauges[at.lower], gauges[at.lower + 1]);
        let wg = self.wetting[at.lower][i].unwrap_or(gb).clamp(ga, gb);
        let g = at.gauge;
        if g <= wg && g < gb {
            // Dry: the level runs from the lower sample's, under the bed, to the bed itself.
            let f = if wg > ga { (g - ga) / (wg - ga) } else { 1.0 };
            return Mixed {
                level: lerp(a.levels[i], bed, f),
                ..Mixed::default()
            };
        }
        let f = if gb > wg { (g - wg) / (gb - wg) } else { 1.0 };
        Mixed {
            level: lerp(bed, b.levels[i], f),
            current: b.currents[i].map(|c| c * f),
            loss: b.loss[i] * f,
            gains: b.gains[i].map(|c| c * f),
        }
    }

    /// Whether cell `i` waits for its wetting gauge, and so has no water and no shore margin.
    pub(crate) fn waits(&self, gauges: &[f64], at: Bracket, i: usize, bed: f64) -> bool {
        if self.samples.len() == 1 {
            return false;
        }
        let (a, b) = (&self.samples[at.lower], &self.samples[at.lower + 1]);
        if a.levels[i] > bed || b.levels[i] <= bed {
            return false;
        }
        let gb = gauges[at.lower + 1];
        let wg = self.wetting[at.lower][i].unwrap_or(gb);
        at.gauge <= wg && at.gauge < gb
    }
}

/// A fall's segments at a gauge, from its records in the two samples that bracket it.
/// `lower` and `upper` are the same fall in each, `wetting` the gauge at which each segment's
/// lip cell first holds water on the way to the upper sample (for a segment only the upper runs).
/// Where both run a segment, its discharge, launch depth and speed and its path are the mix.
/// A segment only the upper runs gives nothing up to its lip's wetting gauge, and from there its
/// discharge and launch depth rise from nothing along the upper's path at the upper's speed. A
/// segment only the lower runs dries toward the upper. A segment with no discharge is left out.
pub fn mix_fall(
    lower: Option<&Fall>,
    upper: Option<&Fall>,
    gauges: [f64; 2],
    gauge: f64,
    wetting: impl Fn(u64) -> Option<f64>,
) -> Option<Fall> {
    let base = upper.or(lower)?;
    let [ga, gb] = gauges;
    let g = gauge.clamp(ga, gb);
    let w = if gb > ga { (g - ga) / (gb - ga) } else { 1.0 };
    let find = |f: Option<&Fall>, id: u64| {
        f.and_then(|f| f.segments.iter().find(|s| s.id == id))
            .cloned()
    };
    let mut ids: Vec<u64> = lower
        .iter()
        .chain(upper.iter())
        .flat_map(|f| f.segments.iter().map(|s| s.id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut segments = Vec::with_capacity(ids.len());
    for id in ids {
        let seg = match (find(lower, id), find(upper, id)) {
            (Some(a), Some(b)) => {
                let lerp = |x: f64, y: f64| x * (1.0 - w) + y * w;
                FallSegment {
                    discharge: lerp(a.discharge, b.discharge),
                    launch_depth: lerp(a.launch_depth, b.launch_depth),
                    launch_speed: lerp(a.launch_speed, b.launch_speed),
                    path: mix_path(&a.path, &b.path, w),
                    below: if w < 0.5 { a.below.clone() } else { b.below },
                    ..a
                }
            }
            (None, Some(b)) => {
                let wg = wetting(id).unwrap_or(gb).clamp(ga, gb);
                if g <= wg {
                    continue;
                }
                let f = if gb > wg { (g - wg) / (gb - wg) } else { 1.0 };
                FallSegment {
                    discharge: b.discharge * f,
                    launch_depth: b.launch_depth * f,
                    ..b
                }
            }
            (Some(a), None) => FallSegment {
                discharge: a.discharge * (1.0 - w),
                launch_depth: a.launch_depth * (1.0 - w),
                ..a
            },
            (None, None) => continue,
        };
        if seg.discharge > 0.0 {
            segments.push(seg);
        }
    }
    (!segments.is_empty()).then(|| Fall {
        name: base.name.clone(),
        above: base.above.clone(),
        segments,
    })
}

/// Two paths mixed at matching shares of their length: each is resampled to the larger point
/// count by distance along it, and the points are mixed.
fn mix_path(a: &[PathPoint], b: &[PathPoint], w: f64) -> Vec<PathPoint> {
    let n = a.len().max(b.len()).max(2);
    let at = |p: &[PathPoint], u: f64| -> PathPoint {
        let total = p[p.len() - 1].distance;
        let d = u * total;
        let k = p
            .windows(2)
            .position(|s| d <= s[1].distance)
            .unwrap_or(p.len().saturating_sub(2));
        let (s, e) = (p[k], p[(k + 1).min(p.len() - 1)]);
        let span = e.distance - s.distance;
        let f = if span > 0.0 {
            ((d - s.distance) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let l = |x: f64, y: f64| x + (y - x) * f;
        PathPoint {
            place: [l(s.place[0], e.place[0]), l(s.place[1], e.place[1])],
            height: l(s.height, e.height),
            time: l(s.time, e.time),
            distance: d,
        }
    };
    (0..n)
        .map(|j| {
            #[expect(clippy::cast_precision_loss, reason = "path point counts are small")]
            let u = j as f64 / (n - 1) as f64;
            let (p, q) = (at(a, u), at(b, u));
            let l = |x: f64, y: f64| x * (1.0 - w) + y * w;
            PathPoint {
                place: [l(p.place[0], q.place[0]), l(p.place[1], q.place[1])],
                height: l(p.height, q.height),
                time: l(p.time, q.time),
                distance: l(p.distance, q.distance),
            }
        })
        .collect()
}
