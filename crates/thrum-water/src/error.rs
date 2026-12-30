//! Refusals shared by map, wave and draw preparation.

/// Invalid water configuration or unavailable preparation dependency.
#[derive(Debug)]
pub enum WaterError {
    /// A previous map writer panicked while holding its lock.
    UnavailableMap,
    /// The selected body index does not exist in this map.
    UnknownBody(usize),
    /// The open-sea constructor requires a sea.
    UnsupportedBody,
    /// A physical wave input is outside the supported domain.
    InvalidSpectrum(String),
    /// The water type contains a nonfinite or out-of-range coefficient.
    InvalidOptics,
    /// The map supplied a nonfinite level.
    InvalidLevel,
    /// The map cannot be represented by this GPU profile.
    UnsupportedMap(&'static str),
    /// Interaction capacities exceed the supported implementation limits.
    InvalidInteractionLimits,
    /// Fall records do not match the map or the declared physical settings.
    InvalidFalls,
    /// The map refused a named fall.
    FallMap(thrum_water_model::WaterError),
    /// Surface detail cannot renew at a zero period.
    InvalidCarriagePeriod,
    /// A declared force wavelength was zero, negative or nonfinite.
    InvalidForceWavelength,
    /// Caustics need either the ambient field or interaction waves.
    MissingCausticWaves,
}
impl std::fmt::Display for WaterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnavailableMap => f.write_str("water map lock is poisoned"),
            Self::UnknownBody(index) => write!(f, "water body {index} is absent from the map"),
            Self::UnsupportedBody => f.write_str("this surface profile requires a sea body"),
            Self::InvalidSpectrum(reason) => write!(f, "water spectrum: {reason}"),
            Self::InvalidOptics => {
                f.write_str("water optical coefficients and reflection controls are outside their supported range")
            }
            Self::InvalidLevel => f.write_str("water level must be finite"),
            Self::UnsupportedMap(reason) => f.write_str(reason),
            Self::InvalidFalls => f.write_str("falls require mapped water, valid settings and a unique river with fall records"),
            Self::FallMap(error) => write!(f, "{}: {}", error.name, error.reason),
            Self::InvalidCarriagePeriod => f.write_str("carriage period must be positive"),
            Self::InvalidForceWavelength => f.write_str("smallest force wavelength must be finite and positive"),
            Self::MissingCausticWaves => f.write_str("caustics require ambient or interaction waves"),
            Self::InvalidInteractionLimits => {
                f.write_str("interaction requires 1–16 solves and at most 64 sources of each kind; the fine level requires interaction")
            }
        }
    }
}
impl std::error::Error for WaterError {}
