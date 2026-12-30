//! The authored surf and the bounds prepared from its section table.
use crate::{Bed, BedPyramid, BreakerSection, CutConfig, ShoreTransform, WaterError};

/// Authored surf capability. Omitting it leaves the original model untouched.
pub struct SurfProfile {
    /// Minimum dispersion depth, metres.
    pub lag_floor: f64,
    /// Breaking height/depth ratio.
    pub breaker_ratio: f64,
    /// Periodic phase/index section table.
    pub section: BreakerSection,
    /// Highest-column controls.
    pub cut: CutConfig,
}

impl Default for SurfProfile {
    fn default() -> Self {
        Self {
            lag_floor: 0.5,
            breaker_ratio: 0.78,
            section: BreakerSection::first(),
            cut: CutConfig::default(),
        }
    }
}

pub(crate) struct Surf {
    pub(super) profile: SurfProfile,
    pub(super) transforms: Vec<Option<ShoreTransform>>,
    pub(super) pyramid: BedPyramid,
    pub(super) section_bands: Vec<(f64, f64, f64)>,
    pub(super) max_throw: f64,
}

impl SurfProfile {
    pub(super) fn validate(&self) -> Result<(), WaterError> {
        if !self.lag_floor.is_finite()
            || self.lag_floor <= 0.0
            || !self.breaker_ratio.is_finite()
            || self.breaker_ratio <= 0.0
            || !self.cut.valid()
        {
            return Err(WaterError::new("surf", "invalid surf profile"));
        }
        Ok(())
    }
}

impl Surf {
    pub(super) fn new(
        profile: SurfProfile,
        transforms: Vec<Option<ShoreTransform>>,
        bed: &Bed,
    ) -> Self {
        Self {
            section_bands: profile
                .section
                .rows()
                .zip(profile.section.rows().skip(1))
                .map(|((lo, a), (hi, b))| {
                    let departure = a
                        .iter()
                        .chain(b)
                        .map(|point| point.throw)
                        .fold(0.0, f64::max);
                    (lo, hi, departure)
                })
                .filter(|&(_, _, departure)| departure > 0.0)
                .collect(),
            max_throw: profile.section.maximum_throw(),
            profile,
            transforms,
            pyramid: BedPyramid::new(bed),
        }
    }
}
