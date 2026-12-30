//! Stationary gravity waves in a stable layer. The near-surface
//! streamlines follow a bell ridge. The upper disturbance retains
//! the first vertical mode of a trapped wave.
use super::grid::{Deck, Patches};
use crate::front::sounding::Sounding;
use crate::{State, smooth};

/// A finite moist airstream crossing a ridge. Terrain and air distances
/// use the same world datum as a point query, in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ridge {
    /// Centre of the ridge in XZ.
    pub summit: [f64; 2],
    /// Unit XZ vector perpendicular to the ridge.
    pub across: [f64; 2],
    /// Elevation at the foot.
    pub elevation: f64,
    /// Relief above the foot.
    pub height: f64,
    /// Half width across the crest at half height.
    pub width: f64,
    /// Along-ridge extent on either side of the summit.
    pub length: f64,
    /// Height above the foot of the elevated moist layer.
    pub level: f64,
    /// Distance to the dry air upstream at time zero. Humidity falls
    /// through the second half of this distance.
    pub supply: f64,
}

/// An additional band of moist air above the main wave crest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RidgeLayer {
    /// Centre height in metres above the foot, before lifting.
    pub level: f64,
    /// Temperature minus dew point in the incoming air, kelvin.
    pub deficit: f64,
}

impl Ridge {
    pub(super) fn columns(
        self,
        source: &Patches,
        deck: &mut Deck,
        state: &State,
        air: Sounding,
        upper: Option<RidgeLayer>,
    ) {
        let [nx, nz] = self.across;
        let [x0, z0] = self.summit;
        let wind = state.parameters().wind;
        let u = nx * wind[0] + nz * wind[1];
        // Nonrotating linear dispersion for a stationary disturbance.
        // The forcing spectrum of an Agnesi ridge falls as exp(-k a).
        let n2 = 9.81 * (0.0098 - 0.001 * air.lapse_rate).max(0.0) / (273.15 + air.temperature);
        let m = std::f64::consts::FRAC_PI_2 / self.level;
        let k = (n2 / (u * u).max(1.0e-6) - m * m).max(0.).sqrt();
        let ka = k * self.width;
        let amplitude = ka * (1. - ka).exp();
        let relief = self.height * u.abs() / u.hypot(n2.sqrt() * self.height).max(1e-6);
        // Use the vertical strain of the first mode and the
        // buoyancy perturbation relative to the crossing wind as
        // a mixing estimate. Both vanish in the absence of lift.
        let strain = m * relief;
        let buoyancy = n2.sqrt() * relief / u.abs().max(1e-6);
        deck.mixing = (strain * buoyancy).min(1.);
        let coverage = smooth(state.parameters().coverage);
        let dry = (nx * deck.travel[0] + nz * deck.travel[1]) * u.signum();
        let scale = self.height;
        // A parabolic profile of saturation deficit in each moist
        // layer gives thinning margins where uplift approaches the
        // condensation height. Air crosses a stationary pressure field.
        let middle = RidgeLayer {
            level: self.level,
            deficit: air.temperature - air.dew_point,
        };
        let lower = RidgeLayer {
            level: 0.6 * scale,
            ..middle
        };
        for (i, band) in [lower, middle].into_iter().chain(upper).enumerate() {
            let wave = i > 0;
            let (response, slope) = (m * band.level).sin_cos();
            let required = band.deficit * super::super::sounding::METRES_PER_K;
            source.sample(deck, |x, z, [lift, moisture], _| {
                let [a, b] = [x - x0, z - z0];
                let downstream = (nx * a + nz * b) * u.signum();
                let along = (-nz * a + nx * b) / self.length;
                let section = relief / (1. + along * along);
                let (displacement, stretch) = if wave {
                    let distance = downstream.max(0.);
                    let phase = k * distance;
                    let crest = -section * amplitude * phase.sin() * (-phase / 22.).exp();
                    // η=A sin(mh). The local depth scales with the
                    // derivative of the lifted coordinate h + η.
                    (crest * response, 1. + m * crest * slope)
                } else {
                    (section / (1. + (downstream / self.width).powi(2)), 1.)
                };
                let centre = self.elevation + band.level + displacement;
                let drying = smooth(2. * (dry - downstream) / self.supply - 1.);
                let anomaly = match i {
                    0 => 0.055 * moisture,
                    1 => 0.14 * moisture,
                    _ => 0.14 * lift,
                };
                let need = (required + scale * (drying + anomaly)).max(0.);
                let excess = (displacement * (1. + 0.035 * lift) - need).max(0.);
                let width = if wave { 0.24 } else { 0.44 };
                let half = (width * scale * excess).sqrt() * stretch;
                let peak = 0.54 * coverage * smooth(excess / (0.30 * scale)).sqrt();
                [centre - half, centre + half, peak, 0.]
            });
        }
    }
}
