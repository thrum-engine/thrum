//! A hollows body: a rectangle of ground whose cells each belong to one hollow, with one
//! level for each hollow. A point's water is its cell's hollow's level
//! where that stands above the cell's bed. The game moves the levels with the tick; the
//! rectangle, the bed and the labels are content and never change while it runs.
use crate::WaterError;
use std::sync::Arc;

/// Label of a cell that belongs to no hollow: its water leaves over the rectangle's edge.
pub const NO_HOLLOW: u32 = u32::MAX;

/// Additional optical attenuation and backscatter for a hollow's water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HollowOptics {
    /// Sediment extinction in inverse metres.
    pub extinction: f32,
    /// RGB backscatter divided by sediment extinction, in the unit interval.
    pub scatter: [f32; 3],
    /// Linear colour multiplier for the submerged bed, in the unit interval.
    pub bed_tint: [f32; 3],
}

/// Limits a profile sets on hollows bodies, counted at preparation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HollowsProfile {
    /// Most cells one hollows body may hold.
    pub max_cells: usize,
    /// Most hollows one hollows body may hold.
    pub max_hollows: usize,
}

impl Default for HollowsProfile {
    fn default() -> Self {
        Self {
            max_cells: 1 << 20,
            max_hollows: 4096,
        }
    }
}

/// The declaration of a hollows body. Cells are squares; cell `(x, z)` covers
/// `origin + [x, z] * spacing` to `origin + [x + 1, z + 1] * spacing`, row-major x-fastest.
#[derive(Clone, Debug)]
pub struct Hollows {
    pub(crate) origin: [f64; 2],
    pub(crate) spacing: f64,
    pub(crate) size: [usize; 2],
    pub(crate) bed: Arc<[f64]>,
    pub(crate) labels: Arc<[u32]>,
    pub(crate) levels: Vec<f64>,
    optical_types: Vec<Option<HollowOptics>>,
}

impl Hollows {
    /// Validate a rectangle, its bed, a label for each cell and a level for each hollow.
    /// # Errors
    /// Refuses a bad grid, nonfinite heights or levels, and a label naming no hollow.
    pub fn new(
        origin: [f64; 2],
        spacing: f64,
        size: [usize; 2],
        bed: Vec<f64>,
        labels: Vec<u32>,
        levels: Vec<f64>,
    ) -> Result<Self, WaterError> {
        let count = size[0].checked_mul(size[1]);
        if origin.iter().any(|v| !v.is_finite())
            || !spacing.is_finite()
            || spacing <= 0.0
            || size.contains(&0)
            || count != Some(bed.len())
            || count != Some(labels.len())
            || bed.iter().chain(&levels).any(|v| !v.is_finite())
            || labels
                .iter()
                .any(|&l| l != NO_HOLLOW && l as usize >= levels.len())
        {
            return Err(WaterError::new("hollows", "invalid hollows grid"));
        }
        Ok(Self {
            origin,
            spacing,
            size,
            bed: bed.into(),
            labels: labels.into(),
            levels,
            optical_types: Vec::new(),
        })
    }

    /// Author the additional optical type of each hollow. An empty table uses the water
    /// contribution's optical type throughout. A missing entry names that same base type.
    /// # Errors
    /// Refuses a wrong table length or invalid attenuation or backscatter.
    pub fn with_optical_types(
        mut self,
        table: Vec<Option<HollowOptics>>,
    ) -> Result<Self, WaterError> {
        if (!table.is_empty() && table.len() != self.hollow_count())
            || table.iter().flatten().any(|optics| {
                !optics.extinction.is_finite()
                    || optics.extinction < 0.0
                    || optics
                        .scatter
                        .iter()
                        .chain(&optics.bed_tint)
                        .any(|x| !(0.0..=1.0).contains(x))
            })
        {
            return Err(WaterError::new("hollows", "invalid optical types"));
        }
        self.optical_types = table;
        Ok(self)
    }

    /// Authored optical overrides in hollow-label order, or an empty table.
    #[must_use]
    pub fn optical_types(&self) -> &[Option<HollowOptics>] {
        &self.optical_types
    }

    /// Number of hollows.
    pub fn hollow_count(&self) -> usize {
        self.levels.len()
    }

    /// Number of cells.
    pub fn cell_count(&self) -> usize {
        self.bed.len()
    }

    /// Present level of each hollow.
    pub fn levels(&self) -> &[f64] {
        &self.levels
    }

    /// Outer corner, spacing and cell counts of the cell-centred bed.
    #[must_use]
    pub fn lattice(&self) -> ([f64; 2], f64, [usize; 2]) {
        (self.origin, self.spacing, self.size)
    }

    /// Bed heights in metres, in x-fastest cell order.
    #[must_use]
    pub fn heights(&self) -> &[f64] {
        &self.bed
    }

    /// Cell-to-hollow labels, in the same order as the heights.
    #[must_use]
    pub fn labels(&self) -> &[u32] {
        &self.labels
    }

    /// The cell holding a world x/z point, or none outside the rectangle.
    pub(crate) fn cell(&self, point: [f64; 2]) -> Option<usize> {
        let x = (point[0] - self.origin[0]) / self.spacing;
        let z = (point[1] - self.origin[1]) / self.spacing;
        if !(x >= 0.0 && z >= 0.0 && x < self.size[0] as f64 && z < self.size[1] as f64) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "coordinates checked within the rectangle"
        )]
        let (ix, iz) = (x as usize, z as usize);
        Some(iz * self.size[0] + ix)
    }

    /// Centre of a cell in world x/z.
    pub(crate) fn centre(&self, i: usize) -> [f64; 2] {
        [
            self.origin[0] + ((i % self.size[0]) as f64 + 0.5) * self.spacing,
            self.origin[1] + ((i / self.size[0]) as f64 + 0.5) * self.spacing,
        ]
    }

    /// The point test: the level standing above a cell, or none where it is dry.
    pub(crate) fn water(&self, i: usize) -> Option<f64> {
        let label = self.labels[i];
        if label == NO_HOLLOW {
            return None;
        }
        let level = self.levels[label as usize];
        (level > self.bed[i]).then_some(level)
    }

    /// The level at a cell: its own water, or on a dry cell the highest level among the
    /// wet cells that touch it (its shore margin), or none.
    pub(crate) fn level_at(&self, i: usize) -> Option<(f64, bool)> {
        if let Some(level) = self.water(i) {
            return Some((level, true));
        }
        self.touching(i)
            .filter_map(|j| self.water(j))
            .reduce(f64::max)
            .map(|level| (level, false))
    }

    fn touching(&self, i: usize) -> impl Iterator<Item = usize> {
        let [w, h] = self.size;
        let (x, z) = (i % w, i / w);
        let xs = x.saturating_sub(1)..=(x + 1).min(w - 1);
        (z.saturating_sub(1)..=(z + 1).min(h - 1))
            .flat_map(move |nz| xs.clone().map(move |nx| nz * w + nx))
            .filter(move |&j| j != i)
    }

    /// Whether a table of levels stands two different levels in wet cells that share an
    /// edge. Such a table cannot come from water that is level in every puddle.
    pub(crate) fn splits_level(&self, levels: &[f64]) -> bool {
        let [w, h] = self.size;
        let wet = |i: usize| {
            let l = self.labels[i];
            (l != NO_HOLLOW && levels[l as usize] > self.bed[i]).then(|| levels[l as usize])
        };
        (0..self.bed.len()).any(|i| {
            let Some(a) = wet(i) else { return false };
            let right = (i % w + 1 < w).then(|| i + 1);
            let down = (i / w + 1 < h).then(|| i + w);
            [right, down]
                .into_iter()
                .flatten()
                .any(|j| wet(j).is_some_and(|b| b.to_bits() != a.to_bits()))
        })
    }
}
