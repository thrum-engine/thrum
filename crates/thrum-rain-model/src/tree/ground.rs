use crate::RainError;

/// A hollows body's ground: square cells, row-major x-fastest, `origin` the first cell's
/// corner. Heights are the ground's at each cell, in metres.
#[derive(Clone, Debug)]
pub struct Ground {
    origin: [f64; 2],
    spacing: f64,
    size: [usize; 2],
    pub(super) heights: Vec<f64>,
    outlets: Vec<bool>,
}

impl Ground {
    /// Validate a grid of heights.
    /// # Errors
    /// Refuses a nonfinite origin or height, a bad spacing or a wrong count.
    pub fn new(
        origin: [f64; 2],
        spacing: f64,
        size: [usize; 2],
        heights: Vec<f64>,
    ) -> Result<Self, RainError> {
        if origin.iter().any(|v| !v.is_finite())
            || !spacing.is_finite()
            || spacing <= 0.0
            || size.contains(&0)
            || size[0].checked_mul(size[1]) != Some(heights.len())
            || heights.iter().any(|v| !v.is_finite())
        {
            return Err(RainError::Ground("invalid grid"));
        }
        // One zero, so the flood's order of heights is the order of their values.
        let heights = heights.into_iter().map(|h| h + 0.0).collect();
        Ok(Self {
            origin,
            spacing,
            size,
            heights,
            outlets: Vec::new(),
        })
    }

    /// Cells that drain into the surrounding ground outside the authored
    /// catchment. Their measured heights still determine the overflow sills.
    /// # Errors
    /// Refuses a mask that does not have one entry per cell.
    pub fn with_outlets(mut self, outlets: Vec<bool>) -> Result<Self, RainError> {
        if outlets.len() != self.heights.len() {
            return Err(RainError::Ground(
                "outlet mask size differs from the ground",
            ));
        }
        self.outlets = outlets;
        Ok(self)
    }

    /// The flood raises low cells on the original lattice.
    pub(super) fn raised(&self, heights: Vec<f64>) -> Self {
        debug_assert_eq!(heights.len(), self.heights.len());
        Self {
            origin: self.origin,
            spacing: self.spacing,
            size: self.size,
            heights,
            outlets: self.outlets.clone(),
        }
    }

    pub(super) fn drains(&self, cell: usize) -> bool {
        self.edge(cell) || self.outlets.get(cell).copied().unwrap_or(false)
    }

    /// Cell counts in x and z.
    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    /// Cell width in metres.
    pub fn spacing(&self) -> f64 {
        self.spacing
    }

    /// The first cell's corner.
    pub fn origin(&self) -> [f64; 2] {
        self.origin
    }

    /// Height of each cell.
    pub fn heights(&self) -> &[f64] {
        &self.heights
    }

    /// A cell's centre in world x/z.
    pub fn centre(&self, i: usize) -> [f64; 2] {
        [
            self.origin[0] + ((i % self.size[0]) as f64 + 0.5) * self.spacing,
            self.origin[1] + ((i / self.size[0]) as f64 + 0.5) * self.spacing,
        ]
    }

    /// The cells that share an edge with a cell.
    pub fn neighbours(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let [w, h] = self.size;
        [
            (!i.is_multiple_of(w)).then(|| i - 1),
            (i % w + 1 < w).then_some(i + 1),
            (i >= w).then(|| i - w),
            (i / w + 1 < h).then_some(i + w),
        ]
        .into_iter()
        .flatten()
    }

    /// Whether a cell lies on the rectangle's edge.
    pub fn edge(&self, i: usize) -> bool {
        let [w, h] = self.size;
        i.is_multiple_of(w) || i % w + 1 == w || i < w || i / w + 1 == h
    }
}
