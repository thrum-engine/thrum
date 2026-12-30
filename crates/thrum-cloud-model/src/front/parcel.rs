//! Material and support of one airborne constituent.
use super::ice::IceSpread;
use crate::smooth;

pub(super) const CLOUD_WATER: f64 = 0.0002;
pub(super) const RAIN_FALL_SPEED: f64 = 7.0;
pub(super) const RAIN_WATER: f64 = 0.00067 * 2. / 3.;

/// Coarse atmospheric constituents. Rain describes an airborne veil. Its optical
/// extinction is never a surface mass flux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condensate {
    /// Convective condensate, including mixed-phase towers and shallow outflow.
    Cloud,
    /// Spread outflow at the stable cap.
    Ice,
    /// Falling precipitation above and below cloud base.
    Rain,
}

/// A smooth support in the moving front frame. The axes are distance
/// along the boundary, altitude above datum, and distance along its normal, in m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parcel {
    /// Centre of the support before the horizontal drift of precipitation.
    pub centre: [f64; 3],
    /// Local displacement in metres of hydrometeors falling from cloud
    /// base to the datum. The Y component is negative for a sloping rain
    /// shaft. Drops falling inside the cloud use the incline instead.
    pub descent: [f64; 3],
    /// Local X/Z displacement from the centre to the top of a rising
    /// or falling support, metres. The bottom has the opposite shift.
    /// Zero for the subcloud shaft, detached cloud and spreading ice.
    pub incline: [f64; 2],
    /// Horizontal spread of ice released over a continuous interval.
    pub spread: Option<IceSpread>,
    /// Positive semi-axes, in the same order.
    pub radii: [f64; 3],
    /// Lower cutoff in metres. Only the shaft can carry rain to the datum.
    pub floor: f64,
    /// Relative concentration before the fine-scale erosion, in [0,1].
    pub concentration: f64,
    /// Constituent carried by this parcel.
    pub phase: Condensate,
}

impl Parcel {
    pub(super) fn at(&self, mut local: [f64; 3]) -> f64 {
        let [dx, dy, dz] = self.descent;
        if self.incline.iter().any(|v| v.abs() > 0.0) {
            let offset = (local[1] - self.centre[1]) / self.radii[1];
            local[0] -= self.incline[0] * offset;
            local[2] -= self.incline[1] * offset;
        }
        if dy < 0.0 {
            let descended = (1.0 + local[1] / dy).clamp(0.0, 1.0);
            local[0] -= dx * descended;
            local[2] -= dz * descended;
        }
        self.profile(local)
    }

    pub(super) fn profile(&self, local: [f64; 3]) -> f64 {
        if local[1] <= self.floor || self.concentration == 0.0 {
            return 0.0;
        }
        let floor = smooth((local[1] - self.floor) / (0.4 * self.radii[1]).min(350.0));
        if let Some(spread) = self.spread {
            return self.concentration * floor * spread.profile(self.centre, self.radii, local);
        }
        let norm2 = (0..3)
            .map(|i| ((local[i] - self.centre[i]) / self.radii[i]).powi(2))
            .sum::<f64>();
        self.concentration * floor * (1.0 - norm2).max(0.0)
    }
}
