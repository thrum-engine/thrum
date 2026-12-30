//! Authored water bodies and the rows shared by the independent surface models.
use crate::Hollows;

/// Bounded additive stage in metres.
#[derive(Clone, Copy, Debug)]
pub struct Stage {
    /// Lowest permitted offset.
    pub min: f64,
    /// Highest permitted offset.
    pub max: f64,
    /// Initial offset.
    pub value: f64,
}

/// Water's spatial preparation parameters.
#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// Maximum shore rise reached monotonically from still water, metres.
    pub margin_height: f64,
    /// Swash depth as a fraction of the row's significant wave height.
    pub swash_ratio: f64,
}

/// Continuous quantities shared by every reader of a body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    /// Water level in metres.
    pub level: f64,
    /// Current in x/z metres per second.
    pub current: [f64; 2],
    /// Amplitude gains for long waves and three cascades.
    pub gains: [f64; 4],
}

impl Row {
    pub(super) fn mix(self, other: Self, w: f64) -> Self {
        Self {
            level: self.level * (1.0 - w) + other.level * w,
            current: std::array::from_fn(|i| self.current[i] * (1.0 - w) + other.current[i] * w),
            gains: std::array::from_fn(|i| self.gains[i] * (1.0 - w) + other.gains[i] * w),
        }
    }
}

/// The `body` of a brink end: a stretch of a chart footprint's edge where the ground drops away
/// and the water leaves as a fall. A brink end joins no body. Preparation does not refuse a
/// footprint cell on it for lower ground outside the footprint beside it, the chart's row there
/// is its own with no mix. Receiving water and its shore margin can reach the rock below.
/// Its `length` is not used and its
/// `mouth` flag is ignored; a chart may have several, beside one source end and one mouth.
pub const BRINK: usize = usize::MAX;

/// A segment on a chart footprint's boundary joining an earlier declaration, or a brink.
#[derive(Clone, Debug)]
pub struct End {
    /// Joined body's index. Earlier indices make cyclic joins impossible. [`BRINK`] declares a
    /// brink end.
    pub body: usize,
    /// End segment endpoints in world x/z.
    pub segment: [[f64; 2]; 2],
    /// Smooth transition distance inside the chart, metres.
    pub length: f64,
    /// Whether receiving-body reach also raises the mix (a mouth).
    pub mouth: bool,
}

impl End {
    /// Whether this end is a brink, where the water leaves as a fall.
    pub fn is_brink(&self) -> bool {
        self.body == BRINK
    }

    pub(crate) fn distance(&self, p: [f64; 2]) -> f64 {
        let [a, b] = self.segment;
        let d = [b[0] - a[0], b[1] - a[1]];
        let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]))
            .clamp(0.0, 1.0);
        (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
    }
}

/// A flow solver's prepared level/current grid and footprint, on the bed's lattice.
#[derive(Clone, Debug)]
pub struct Chart {
    /// Level at each bed centre, row-major.
    pub levels: Vec<f64>,
    /// Current at each bed centre.
    pub currents: Vec<[f64; 2]>,
    /// Centres belonging to the footprint.
    pub footprint: Vec<bool>,
    /// Source and receiving ends; a spring may omit its source.
    pub ends: Vec<End>,
}

impl Chart {
    pub(super) fn contains(&self, weights: [(usize, f64); 4]) -> bool {
        weights
            .iter()
            .all(|&(i, a)| a <= 1e-12 || self.footprint[i])
    }
}

/// Declaration of one kind of water.
#[derive(Clone, Debug)]
pub enum BodyKind {
    /// An unbounded level sea.
    Sea,
    /// Connected fill from a world x/z seed.
    Basin {
        /// World seed inside the bed.
        seed: [f64; 2],
    },
    /// Authored steady flow.
    Chart(Chart),
    /// Puddles in the hollows of a rectangle of ground with its own bed; the body's
    /// `level`, `stage` and `gains` are unused, and its levels are set with `set_levels`.
    Hollows(Hollows),
}

/// Named declaration. Engine code contains no game-specific water presets.
#[derive(Clone, Debug)]
pub struct Body {
    /// Unique diagnostic name.
    pub name: String,
    /// Kind and authored spatial data.
    pub kind: BodyKind,
    /// Base level (charts use their grid instead).
    pub level: f64,
    /// Declared stage range and initial value.
    pub stage: Stage,
    /// Exposed wind fetch in metres. Used by `Map::set_forcing` to update shelter.
    pub fetch: f64,
    /// Fetch-selected wave gains, recomputed by the caller when forcing changes.
    pub gains: [f64; 4],
}

/// An answer on still water or on a shore margin; depth may be negative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapSample {
    /// Index of the owning declaration; a chart keeps ownership through a join.
    pub body: usize,
    /// Mixed row at this point.
    pub row: Row,
    /// Ground height; none beyond the bed extent.
    pub bed: Option<f64>,
    /// Still depth, infinite beyond the bed.
    pub depth: f64,
}

/// What a hollows body answers at a point inside its rectangle: water, margin or dry.
pub(super) struct HollowsAnswer(pub(super) Option<MapSample>);

impl Body {
    /// A point inside a hollows rectangle is answered by that body alone: its cell's water,
    /// its shore margin, or dry.
    pub(super) fn sample_hollows(&self, id: usize, point: [f64; 2]) -> Option<HollowsAnswer> {
        let BodyKind::Hollows(h) = &self.kind else {
            return None;
        };
        let cell = h.cell(point)?;
        Some(HollowsAnswer(h.level_at(cell).map(|(level, _)| {
            MapSample {
                body: id,
                row: Row {
                    level,
                    ..Row::default()
                },
                bed: Some(h.bed[cell]),
                depth: level - h.bed[cell],
            }
        })))
    }
}
