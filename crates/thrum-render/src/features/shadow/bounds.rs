//! Finite caster boxes and conservative half-space tests.
pub(super) fn clip_planes(matrix: glam::Mat4) -> [glam::Vec4; 6] {
    let [x, y, z, w] = std::array::from_fn(|row| matrix.row(row));
    [w + x, w - x, w + y, w - y, z, w - z]
}

/// Finite world-space bounds for the contribution's selected opaque casters.
#[derive(Clone, Copy)]
pub struct ShadowBounds {
    min: [f32; 3],
    max: [f32; 3],
}

impl ShadowBounds {
    /// Check a world-space axis-aligned box. Flat bounds are valid.
    #[must_use]
    pub fn new(min: [f32; 3], max: [f32; 3]) -> Option<Self> {
        (0..3)
            .all(|axis| min[axis].is_finite() && max[axis].is_finite() && min[axis] <= max[axis])
            .then_some(Self { min, max })
    }

    /// Its lowest corner and its highest.
    #[must_use]
    pub const fn corners(self) -> [[f32; 3]; 2] {
        [self.min, self.max]
    }

    /// Whether a lamp at the first three lanes, which reaches as far as the fourth, lights any of it.
    pub(crate) fn within_reach(self, [x, y, z, reach]: [f32; 4]) -> bool {
        let at = [x, y, z];
        let away: f32 = (0..3)
            .map(|axis| {
                let nearest = at[axis].clamp(self.min[axis], self.max[axis]);
                (nearest - at[axis]).powi(2)
            })
            .sum();
        away <= reach * reach
    }

    /// Smallest box containing both inputs.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|axis| self.min[axis].min(other.min[axis])),
            max: std::array::from_fn(|axis| self.max[axis].max(other.max[axis])),
        }
    }

    /// Enlarge the box by a world-space displacement bound on either side.
    #[must_use]
    pub fn expanded(self, displacement: [f32; 3]) -> Option<Self> {
        if displacement.iter().any(|value| *value < 0.0) {
            return None;
        }
        Self::new(
            std::array::from_fn(|axis| self.min[axis] - displacement[axis]),
            std::array::from_fn(|axis| self.max[axis] + displacement[axis]),
        )
    }

    /// Conservatively test against a prepared WebGPU clip volume.
    #[must_use]
    pub fn overlaps_clip(self, view_proj: [[f32; 4]; 4]) -> bool {
        self.overlaps_planes(
            &clip_planes(glam::Mat4::from_cols_array_2d(&view_proj)),
            16.0,
        )
    }

    pub(crate) fn depth_interval(self, axis: [f32; 3]) -> (f32, f32) {
        let mut min = 0.0;
        let mut max = 0.0;
        for (i, weight) in axis.into_iter().enumerate() {
            let a = weight * self.min[i];
            let b = weight * self.max[i];
            min += a.min(b);
            max += a.max(b);
        }
        (min, max)
    }
}

impl ShadowBounds {
    pub(super) fn overlaps_planes(self, planes: &[glam::Vec4], roundoff: f32) -> bool {
        let bounds = self;
        let magnitude = glam::Vec3::from_array(bounds.min)
            .abs()
            .max(glam::Vec3::from_array(bounds.max).abs());
        !planes.iter().any(|plane| {
            let (_, high) = bounds.depth_interval(plane.truncate().to_array());
            // Keep boxes at the clip boundary despite CPU/GPU rounding.
            let guard = roundoff
                * f32::EPSILON
                * (magnitude.dot(plane.truncate().abs()) + plane.w.abs() + 1.0);
            high + plane.w < -guard
        })
    }
}
