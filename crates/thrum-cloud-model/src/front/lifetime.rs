//! Time and depth scales shared by release, travel and sampling.
use crate::smooth;

/// Time from the onset of deep convection to falling precipitation.
pub(super) const RAIN_DELAY: f64 = 200.0;
/// Time after supply ends until the last rising heads have evaporated.
pub(super) const FADE: f64 = 260.0;
/// Time after the supply ends for the last shower to evaporate.
pub(super) const SHOWER_TAIL: f64 = 490.0;
/// Upper bound on the time a parcel of ice travels in the cap wind.
pub(super) const ICE_TRAVEL: f64 = 720.0;
/// Effective depth of the outflow in units of feeder radius.
pub(super) const ICE_DEPTH: f64 = 0.46;

pub(super) const RAIN_DEPTH: f64 = 2700.0;
pub(super) const RAIN_RANGE: f64 = 2800.;

pub(super) fn rain_source(depth: f64) -> f64 {
    smooth((depth - RAIN_DEPTH) / RAIN_RANGE)
}
