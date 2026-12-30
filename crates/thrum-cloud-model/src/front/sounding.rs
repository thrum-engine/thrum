use crate::smooth;

/// Relative cooling of 8 K per kilometre up to saturation.
pub(super) const METRES_PER_K: f64 = 125.0;

/// Atmosphere on the warm side of an advancing boundary, from the ground to the cap.
/// This is a reduced game model for convective weather, not a forecast sounding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sounding {
    /// Air temperature at the ground, degrees Celsius.
    pub temperature: f64,
    /// Dew point at the ground, degrees Celsius, at most the air temperature.
    pub dew_point: f64,
    /// Decrease of ambient temperature per kilometre up to the cap, K/km.
    pub lapse_rate: f64,
    /// Height of the stable cap above the ground datum, metres.
    pub cap: f64,
    /// Upper minus lower horizontal wind in world X/Z, metres per weather second.
    pub shear: [f64; 2],
}

pub(super) const FREEZING_RANGE: f64 = 38.;

impl Sounding {
    pub(crate) fn valid(self) -> bool {
        (-20.0..=45.0).contains(&self.temperature)
            && (-60.0..=self.temperature).contains(&self.dew_point)
            && (0.0..=10.0).contains(&self.lapse_rate)
            && (1_000.0..=16_000.0).contains(&self.cap)
            && self.shear.iter().all(|v| v.abs() <= 60.0)
    }

    pub(super) fn base(self) -> f64 {
        (self.temperature - self.dew_point) * METRES_PER_K
    }

    pub(super) fn freezing(self) -> [f64; 3] {
        // Normalize the ambient temperature deficit over the range
        // from the melting point to homogeneous freezing at -38 C.
        [
            -self.temperature / FREEZING_RANGE,
            self.lapse_rate / (1000. * FREEZING_RANGE),
            self.cap,
        ]
    }

    pub(super) fn frozen_cap(self) -> f64 {
        let [base, gradient, cap] = self.freezing();
        smooth(base + gradient * cap)
    }
}
