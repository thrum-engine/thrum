//! Equilibrium for a local parcel and its surrounding patch. Moist enthalpy per cp is h = dry +
//! K q_total. In saturated air it is also T + K q_sat(T), a strictly
//! increasing function of T. Invert that curve once, at fixed pressure.

use crate::front::moisture;
use std::sync::LazyLock;

pub(super) const CP: f64 = 1005.;
const LATENT: f64 = 2_500_000.;
pub(super) const K: f64 = LATENT / CP;
pub(super) const G: f64 = 9.81;

/// Driver of heat and moisture exchange for a radiative ground row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MistSurface {
    /// A water surface at this temperature in °C. Both sensible
    /// and latent exchange are active.
    Water(f64),
    /// A radiatively cooling surface. Supply the temperature deficit
    /// in K at full cooling. There is no additional water source.
    Ground(f64),
}

/// Current near-surface air, after condensation or evaporation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MistSample {
    /// Air temperature in °C, including latent heating.
    pub temperature: f64,
    /// Mass of water vapour per kg dry air, kg/kg.
    pub vapour: f64,
    /// Suspended liquid mass per cubic metre of air, kg/m³.
    pub liquid_water: f64,
    /// Upward sensible heat flux in W/m². Negative on cooling.
    pub sensible_flux: f64,
    /// Horizontal offset of the upper air from the base, in world XZ metres.
    pub shear: [f64; 2],
    /// Fraction of mixing energy supplied by surface heating.
    pub convective: f64,
    /// Fraction of outside air needed to evaporate all the liquid.
    pub clearing_fraction: f64,
    /// Curvature of the liquid response to entrainment. See `retained`.
    pub dilution_curve: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mix {
    // At fixed pressure enthalpy/cp is dry + K * total.
    pub(super) dry: f64,
    pub(super) total: f64,
}

impl Mix {
    pub(super) fn new(t: f64, dew: f64) -> Self {
        Self {
            dry: t,
            total: moisture::saturated_ratio(dew),
        }
    }

    pub(super) fn toward(self, other: Self, share: f64) -> Self {
        Self {
            dry: self.dry + (other.dry - self.dry) * share,
            total: self.total + (other.total - self.total) * share,
        }
    }

    pub(super) fn adjust(self) -> MistSample {
        self.condensed(balance(self))
    }

    fn condensed(self, liquid: f64) -> MistSample {
        let temperature = self.dry + K * liquid;
        let vapour = self.total - liquid;
        MistSample {
            temperature,
            vapour,
            liquid_water: liquid * moisture::dry_density(temperature, vapour),
            sensible_flux: 0.,
            shear: [0.; 2],
            convective: 0.,
            clearing_fraction: 1.,
            dilution_curve: [0.; 2],
        }
    }
}

impl MistSample {
    // At fixed pressure the two reservoirs mix linearly. Find the first
    // clear mixture, then fit a cubic through the original, two intermediate
    // and clear parcels. This keeps phase changes off the sampling path.
    pub(super) fn entrainment(&mut self, local: Mix, air: Mix) {
        self.fit(local, air, cloudy, |p| p.adjust().liquid_water);
    }

    fn fit(
        &mut self,
        local: Mix,
        air: Mix,
        cloudy: impl Fn(Mix) -> bool,
        liquid: impl Fn(Mix) -> f64,
    ) {
        if self.liquid_water <= 0. {
            return;
        }
        let mut wet = 0.;
        let mut clear = 1.;
        for _ in 0..20 {
            let at = f64::midpoint(wet, clear);
            let parcel = local.toward(air, at);
            if cloudy(parcel) {
                wet = at;
            } else {
                clear = at;
            }
        }
        let curvature = |at: f64| {
            let wet = liquid(local.toward(air, at * clear));
            (wet / (self.liquid_water * (1. - at)) - 1.) / at
        };
        let lo = curvature(0.25);
        let hi = curvature(0.75);
        let b = 2. * (hi - lo);
        self.clearing_fraction = clear;
        self.dilution_curve = [lo - 0.25 * b, b];
    }

    /// Liquid retained after replacing part of a wet parcel with fresh air.
    /// The wake cannot exceed the undisturbed envelope.
    #[must_use]
    pub fn retained(self, outside: f64) -> f64 {
        let q = (outside / self.clearing_fraction).clamp(0., 1.);
        let [a, b] = self.dilution_curve;
        ((1. - q) * (1. + q * (a + b * q))).clamp(0., 1.)
    }
}

// Within a step ground cooling follows c(t) = target + (c0 - target)
// exp(-t / response). Retain that transient when the layer warms.
#[derive(Clone, Copy)]
pub(super) struct Cooling {
    pub(super) initial: f64,
    pub(super) target: f64,
    pub(super) response: f64,
}

impl Cooling {
    // Convolve c(t) with the first-order response of the near-surface air.
    // Includes the surface exchange rate, but excludes the deficit in K.
    pub(super) fn transfer(self, t: f64, contact: f64, rate: f64) -> f64 {
        let decay = 1. / self.response;
        let fast = rate.max(decay);
        let slow = rate.min(decay);
        let diff = fast - slow;
        // The equal-rates limit is t exp(-rt). Use expm1 near the limit
        // and keep both exponents nonpositive even on a very long step.
        let time = if diff > 0. {
            -(-diff * t).exp_m1() / diff
        } else {
            t
        };
        let transient = (-slow * t).exp() * time;
        let steady = -(-rate * t).exp_m1() * (contact / rate);
        (self.target * steady + (self.initial - self.target) * (transient * contact))
            .clamp(0., steady)
    }
}

impl MistSample {
    pub(super) fn envelope(self, supply: f64) -> [f64; 2] {
        // In stable air share liquid between depth and peak equally.
        // Buoyant transport can reach the full mixing height, diluting
        // the updraft. Preserve depth times peak in either regime.
        if supply > 0. {
            let stable = supply.sqrt();
            let depth = stable + (1. - stable) * self.convective;
            [depth, supply / depth]
        } else {
            [0.; 2]
        }
    }
}

const FIRST: f64 = -48.;
const PER_DEGREE: f64 = 32.;
const LAST: usize = 272 * 32;

// Walk the same mixed-phase saturation curve as the parcel solver.
// Populate regularly spaced enthalpy knots by linear interpolation.
// Legal soundings and water temperatures fit inside [-48,224] in h.
static SATURATION: LazyLock<Box<[f64]>> = LazyLock::new(|| {
    let knot = |i: i32| {
        let t = FIRST + f64::from(i) / (2. * PER_DEGREE);
        let q = moisture::saturated_ratio(t);
        (t + K * q, q)
    };
    let mut i = -16;
    let mut lo = knot(i);
    i += 1;
    let mut hi = knot(i);
    (0..=LAST)
        .map(|j| {
            let h = FIRST + j as f64 / PER_DEGREE;
            while hi.0 < h {
                lo = hi;
                i += 1;
                hi = knot(i);
            }
            lo.1 + (hi.1 - lo.1) * ((h - lo.0) / (hi.0 - lo.0))
        })
        .collect()
});

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "nonnegative bounded saturation index"
)]
pub(super) fn estimate(parcel: Mix) -> (f64, f64) {
    let h = parcel.dry + K * parcel.total;
    let x = ((h - FIRST) * PER_DEGREE).clamp(0., LAST as f64);
    let i = (x as usize).min(LAST - 1);
    let knots = &*SATURATION;
    let dq = knots[i + 1] - knots[i];
    let q = knots[i] + (x - i as f64) * dq;
    // dT/dh = 1 - K dq/dh. This is also the reciprocal slope of
    // L + q_sat(dry + K L) as a function of liquid mixing ratio L.
    (parcel.total - q, 1. - K * PER_DEGREE * dq)
}

fn liquid(parcel: Mix) -> f64 {
    estimate(parcel).0.max(0.)
}

/// The sign of q_total - q_sat(h) distinguishes the two phases.
/// Around saturation use the direct test. The guard interval exceeds
/// the largest interpolation error over the legal temperature range.
pub(super) fn cloudy(parcel: Mix) -> bool {
    let residual = estimate(parcel).0;
    if residual.abs() < 1e-8 {
        parcel.total > moisture::saturated_ratio(parcel.dry)
    } else {
        residual > 0.
    }
}

/// For a single reservoir recover the balance at full precision. The
/// adjacent knots give a good slope for both corrections. Re-evaluate
/// the residual against the storm's pressure law each time.
fn balance(parcel: Mix) -> f64 {
    let excess = parcel.total - moisture::saturated_ratio(parcel.dry);
    if excess <= 0. {
        return 0.;
    }
    let bound = excess.min((45. - parcel.dry).max(0.) / K);
    let (guess, inverse) = estimate(parcel);
    let mut liquid = guess.clamp(0., bound);
    for _ in 0..2 {
        let residual = parcel.total - liquid - moisture::saturated_ratio(parcel.dry + K * liquid);
        liquid = (liquid + inverse * residual).clamp(0., bound);
    }
    liquid
}

pub(super) fn resolve(parcel: Mix, outside: Mix) -> MistSample {
    let mut sample = parcel.condensed(liquid(parcel));
    sample.fit(
        parcel,
        outside,
        |p| liquid(p) > 0.,
        |p| p.condensed(liquid(p)).liquid_water,
    );
    sample
}
