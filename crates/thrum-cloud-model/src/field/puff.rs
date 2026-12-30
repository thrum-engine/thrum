//! CPU puff geometry and point density. The column integral lives alongside them.
pub(super) mod clusters;
pub(super) mod column;
mod generation;
mod shape;
#[cfg(test)]
mod tests;

use super::billow::plume_edge_density;
use super::{HEAPED_COARSE_SCALE, HEAPED_FINE_OFFSET};
use crate::{Density, Field, HeapedForm, State, Type};
pub use clusters::HEAPED_FIRM_POWER;
use clusters::firm;
pub use column::ProceduralColumn;
pub use shape::{HeapedCell, HeapedPuff, HeapedShape, HeapedSphere};

/// Isotropic fine erosion stretch for the puff recipe.
pub const PUFF_FINE_STRETCH: f64 = 4.3;

impl Field {
    pub(super) fn puff_density(
        &self,
        point: [f64; 3],
        state: &State,
        kind: Type,
        fidelity: Density,
    ) -> f64 {
        let parameters = state.parameters();
        let height = point[1] - kind.base;
        if height <= 0.0 || (parameters.coverage == 0.0 && parameters.tower.is_none()) {
            return 0.0;
        }
        let air = [point[0], point[2]];
        let extinction = kind.extinction();
        let eroding = !matches!(fidelity, Density::Uneroded);
        let heaped = self.heaped_profile(point, state.time(), parameters, state.procedural_share());
        let heaped_density = if heaped <= 0.0 {
            0.0
        } else if self.heaped_form == HeapedForm::Plumes {
            let threshold = self.plume_threshold(point, state.time(), kind.base, fidelity);
            plume_edge_density(heaped, threshold, height)
        } else {
            let threshold = self.heaped_threshold(point, fidelity);
            firm((heaped - threshold) / (1.0 - threshold))
        };
        let deck = if kind.deck > 0.0 {
            let (coverage, depth) = self.deck(air, state.time(), parameters, kind);
            let sigma = extinction * column::Deck::new(coverage, depth, kind.profile).at(height);
            if eroding && self.profile.erosion > 0.0 && sigma > 0.0 {
                let detail = match fidelity {
                    Density::Full => self.detail_noise(point),
                    _ => self.profile.detail_mean,
                };
                self.erode(sigma, extinction, self.shape_noise(point), detail, false)
                    * self.bank_shape(point, height / depth, kind.deck)
            } else {
                sigma
            }
        } else {
            0.0
        };
        (extinction * heaped_density).max(deck)
    }

    /// Strength-weighted, uneroded puff profile at a point in the air frame.
    ///
    /// This is the value that a weather-volume voxel holds before the firm edge.
    pub fn heaped_profile(
        &self,
        point: [f64; 3],
        time: f64,
        parameters: crate::Parameters,
        share: f64,
    ) -> f64 {
        let kind = self.kind(parameters.kind);
        let height = point[1] - kind.base;
        if height <= 0.0 {
            return 0.0;
        }
        if self.heaped_form == HeapedForm::Plumes {
            return self.plume_profile(point, time, parameters, share);
        }
        let air = [point[0], point[2]];
        self.with_clusters(
            air,
            time,
            parameters.coverage,
            (1.0 - kind.deck) * share,
            self.profile.puff_fade,
            |clusters| {
                clusters
                    .iter()
                    .filter(|cluster| height < cluster.top() && cluster.contains_column(air))
                    .map(|cluster| {
                        cluster.cell.strength * cluster.profile(air, height, self.profile.puff_fade)
                    })
                    .fold(0.0, f64::max)
            },
        )
    }

    /// Noise threshold for the erosion of puffs at an air-frame point.
    pub fn heaped_threshold(&self, point: [f64; 3], fidelity: Density) -> f64 {
        if matches!(fidelity, Density::Uneroded) || self.profile.puff_erosion == 0.0 {
            0.0
        } else {
            self.puff_threshold(point, fidelity, self.profile.puff_erosion)
        }
    }

    fn puff_threshold(&self, point: [f64; 3], fidelity: Density, erosion: f64) -> f64 {
        let coarse = 1.0 - self.shape_noise(point.map(|axis| axis * HEAPED_COARSE_SCALE));
        let fine = if matches!(fidelity, Density::Full) {
            let fine_point = std::array::from_fn(|i| {
                point[i] * HEAPED_COARSE_SCALE * PUFF_FINE_STRETCH + HEAPED_FINE_OFFSET[i]
            });
            1.0 - self.shape_noise(fine_point)
        } else {
            self.profile.detail_mean
        };
        erosion * (0.72 * coarse + 0.28 * fine)
    }
}
