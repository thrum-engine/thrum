use crate::{Cascade, Component, GRAVITY, SeaError};
use std::{
    f64::consts::{PI, TAU},
    sync::Arc,
};

const SPLIT: f64 = TAU / 20.0;
const MIN_K: f64 = 1e-5;
const LONG_RADIAL: u32 = 24;
const DIRECTIONS: u32 = 8;

/// A narrow Gaussian swell train in log wavenumber (standard deviation 0.08,
/// support truncated at eight standard deviations, below f64 power resolution).
#[derive(Clone, Copy, Debug)]
pub struct Swell {
    /// Significant height in metres.
    pub significant_height: f64,
    /// Peak wavelength in metres, inside the represented spectrum.
    pub wavelength: f64,
    /// Travel direction in radians.
    pub direction: f64,
}

/// Physical driving inputs, independent of any game's named settings.
#[derive(Clone, Debug)]
pub struct Forcing {
    /// Wind at ten metres, metres per second (nonnegative).
    pub wind_speed: f64,
    /// Wind travel direction in radians.
    pub wind_direction: f64,
    /// Fetch in metres (positive).
    pub fetch: f64,
    /// Superposed swell trains.
    pub swells: Vec<Swell>,
}

impl Forcing {
    /// Height variance in the long band and the three cascade bands, without
    /// allocating Fourier modes. Uses log-k quadrature over the profile's bands.
    /// # Errors
    /// Rejects nonfinite or out-of-range physical forcing.
    pub fn band_variances(&self) -> Result<[f64; 4], SeaError> {
        self.validate()?;
        let wind = WindPeak::of(self);
        let edges = [
            MIN_K,
            SPLIT,
            PI * 256.0 / 160.0,
            PI * 256.0 / (37.0 * 1.001_f64.sqrt()),
            PI * 256.0 / (9.0 * 1.003_f64.sqrt()),
        ];
        Ok(std::array::from_fn(|band| {
            integrate(edges[band], edges[band + 1], 12288, |k| {
                self.density(wind, k)
            })
        }))
    }

    fn validate(&self) -> Result<(), SeaError> {
        if !self.wind_speed.is_finite()
            || self.wind_speed < 0.0
            || !self.wind_direction.is_finite()
            || !self.fetch.is_finite()
            || self.fetch <= 0.0
            || self.swells.iter().any(|s| {
                !s.significant_height.is_finite()
                    || s.significant_height < 0.0
                    || !s.wavelength.is_finite()
                    || !(0.1..=10000.0).contains(&s.wavelength)
                    || !s.direction.is_finite()
            })
        {
            return Err(SeaError::InvalidInput);
        }
        Ok(())
    }

    /// Omnidirectional variance density per unit log wavenumber.
    /// Fetch-limited JONSWAP, approaching Pierson–Moskowitz at full development.
    /// The frequency-to-log-k Jacobian is omega/2 for deep water.
    pub fn log_density(&self, k: f64) -> f64 {
        self.density(WindPeak::of(self), k)
    }

    fn density(&self, wind: WindPeak, k: f64) -> f64 {
        let mut density = wind.log_density(k);
        for swell in &self.swells {
            let u = (k / (TAU / swell.wavelength)).ln() / 0.08;
            if u.abs() <= 8.0 {
                density += (swell.significant_height / 4.0).powi(2) * (-0.5 * u * u).exp()
                    / (0.08 * TAU.sqrt());
            }
        }
        density
    }

    fn directional_density(&self, wind: WindPeak, k: f64, angle: f64) -> f64 {
        // The wind loses directionality toward the short-wave tail. The peak
        // and swell use normalized cosine-power spreading (s=10 and s=25),
        // rather than treating a swell as eight broadly crossing trains.
        let b = 0.95 / (1.0 + k / SPLIT);
        let mut value = wind.log_density(k)
            * ((1.0 - b) / TAU + b * spreading(angle - self.wind_direction, 10));
        for swell in &self.swells {
            value += swell_density(*swell, k) * spreading(angle - swell.direction, 25);
        }
        value
    }
}

/// What the wind and its fetch say of the spectrum, whatever the wavenumber.
#[derive(Clone, Copy)]
struct WindPeak {
    speed: f64,
    omega: f64,
    alpha: f64,
    gamma: f64,
}

impl WindPeak {
    fn of(forcing: &Forcing) -> Self {
        let dimensionless_fetch = forcing.fetch * GRAVITY / forcing.wind_speed.powi(2);
        let omega_pm = 0.877 * GRAVITY / forcing.wind_speed;
        let omega = (22.0 * GRAVITY / forcing.wind_speed * dimensionless_fetch.powf(-1.0 / 3.0))
            .max(omega_pm);
        Self {
            speed: forcing.wind_speed,
            omega,
            alpha: (0.076 * dimensionless_fetch.powf(-0.22)).max(0.0081),
            gamma: if omega > omega_pm { 3.3 } else { 1.0 },
        }
    }

    fn log_density(self, k: f64) -> f64 {
        if self.speed <= 0.0 {
            return 0.0;
        }
        let omega = (GRAVITY * k).sqrt();
        let sigma: f64 = if omega <= self.omega { 0.07 } else { 0.09 };
        let peak = (-0.5 * ((omega / self.omega - 1.0) / sigma).powi(2)).exp();
        0.5 * self.alpha * GRAVITY.powi(2) / omega.powi(4)
            * (-1.25 * (self.omega / omega).powi(4)).exp()
            * self.gamma.powf(peak)
    }
}

fn swell_density(swell: Swell, k: f64) -> f64 {
    let u = (k / (TAU / swell.wavelength)).ln() / 0.08;
    if u.abs() > 8.0 {
        return 0.0;
    }
    (swell.significant_height / 4.0).powi(2) * (-0.5 * u * u).exp() / (0.08 * TAU.sqrt())
}

fn spreading(angle: f64, exponent: i32) -> f64 {
    // Integral cos^(2s)(theta/2) dtheta = 2pi * C(2s,s) / 4^s.
    let normalization = match exponent {
        10 => 1_048_576.0 / (TAU * 184_756.0),
        25 => 1_125_899_906_842_624.0 / (TAU * 126_410_606_437_752.0),
        _ => unreachable!("the physical profile uses two fixed spreads"),
    };
    normalization * (angle * 0.5).cos().powi(2 * exponent)
}

fn long_weights(direction: f64, exponent: i32) -> [f64; 8] {
    let offsets: [f64; 8] = std::array::from_fn(|i| {
        let angle =
            TAU * f64::from(u32::try_from(i).expect("eight directions")) / f64::from(DIRECTIONS);
        angle - direction
    });
    let mut weights = offsets.map(|a| spreading(a, exponent));
    // Remove the transverse first moment. Eight samples of a narrow
    // swell can steer it by six degrees. Project once more if the
    // nonnegative clamp removed a tail on the first pass.
    let transverse = offsets.map(f64::sin);
    for _ in 0..2 {
        let [drift, response] = weights
            .iter()
            .zip(transverse)
            .fold([0., 0.], |[y, yy], (w, s)| [y + w * s, yy + w * s * s]);
        let correction = drift / response;
        for (weight, s) in weights.iter_mut().zip(transverse) {
            *weight *= (1.0 - correction * s).max(0.0);
        }
    }
    let total: f64 = weights.iter().sum();
    for weight in &mut weights {
        *weight /= total;
    }
    weights
}

// Integrate only once around each radial interval. Share each sample
// between its two neighbouring wave numbers, preserving both variance
// and its first moment in k. The ends belong to the outermost rings.
fn radial_power<const N: usize>(
    rings: &[f64; 24],
    density: impl Fn(f64) -> [f64; N],
) -> [[f64; N]; 24] {
    const SAMPLES: u32 = LONG_RADIAL * 512;
    let step = (SPLIT / MIN_K).ln() / f64::from(SAMPLES);
    let mut result = [[0.; N]; 24];
    let mut upper = 1;
    for i in 0..SAMPLES {
        let k = MIN_K * ((f64::from(i) + 0.5) * step).exp();
        while upper + 1 < rings.len() && k > rings[upper] {
            upper += 1;
        }
        let a = rings[upper - 1];
        let t = ((k - a) / (rings[upper] - a)).clamp(0., 1.);
        for (index, v) in density(k).into_iter().enumerate() {
            let power = v * step;
            result[upper - 1][index] += (1. - t) * power;
            result[upper][index] += t * power;
        }
    }
    result
}

// The basis never follows the weather. Stagger the directions of
// adjacent rings so that a narrow lobe can travel downwind, and avoid
// splitting its energy between the same two headings at all k.
fn long_components(forcing: &Forcing, wind: WindPeak) -> Vec<Component> {
    // Spend two thirds of the rings on the 20–512 m wind sea and
    // retain coverage up to very long swells and the low-k wind tail.
    const LOG_JITTER: f64 = 0.016;
    let low = MIN_K * LOG_JITTER.exp();
    let high = SPLIT / LOG_JITTER.exp();
    let fetch = TAU / 512.;
    let swell = TAU / 16_000.;
    let rings = std::array::from_fn(|r| {
        let r = f64::from(u32::try_from(r).expect("radial ring"));
        if r < 2. {
            low * (swell / low).powf(r / 2.)
        } else if r < 8. {
            swell * (fetch / swell).powf((r - 2.) / 6.)
        } else {
            fetch * (high / fetch).powf((r - 8.) / 15.)
        }
    });
    let wind_direction = forcing.wind_direction.rem_euclid(TAU);
    let wind = radial_power(&rings, |k| {
        let b = 0.95 / (1. + k / SPLIT);
        let power = wind.log_density(k);
        [power * (1. - b) / f64::from(DIRECTIONS), power * b]
    });
    let swells: Vec<_> = forcing
        .swells
        .iter()
        .map(|swell| {
            let energy = radial_power(&rings, |k| [swell_density(*swell, k)]);
            (swell.direction.rem_euclid(TAU), energy)
        })
        .collect();
    let mut result = Vec::with_capacity(192);
    for radial in 0..LONG_RADIAL {
        let r = usize::try_from(radial).expect("radial ring");
        let offset = (f64::from(radial) * 0.381_966_011_250_105_1).fract();
        let delta = TAU * offset / f64::from(DIRECTIONS);
        let weights = long_weights(wind_direction - delta, 10);
        let [spread, directed] = wind[r];
        let mut powers = weights.map(|w| spread + directed * w);
        for (bearing, energy) in &swells {
            for (p, w) in powers.iter_mut().zip(long_weights(bearing - delta, 25)) {
                *p += energy[r][0] * w;
            }
        }
        for direction in 0..DIRECTIONS {
            let id = radial * DIRECTIONS + direction;
            let angle = TAU * f64::from(direction) / f64::from(DIRECTIONS) + delta;
            // Decouple the periods within a ring without moving its energy far from the node.
            let jitter = (f64::from(id + 1) * 2.0_f64.sqrt()).fract() - 0.5;
            let k = rings[r] * (2. * LOG_JITTER * jitter).exp();
            result.push(Component {
                wave_vector: [k * angle.cos(), k * angle.sin()],
                amplitude: (2. * powers[usize::try_from(direction).expect("eight directions")])
                    .sqrt(),
                phase: phase(id),
            });
        }
    }
    result
}

/// One finite physical profile, with immutable sample identities across forcing changes.
/// Heights represent k in [1e-5, finest Nyquist); the shorter tail is slope variance.
#[derive(Clone, Debug)]
pub struct Spectrum {
    /// At most 192 nonperiodic components, all wavelengths at least 20 m.
    pub long: Vec<Component>,
    /// Three disjoint bands on their own Fourier lattices.
    pub cascades: [Cascade; 3],
    /// Unresolved short-wave slope variance (not height displacement).
    pub tail_slope_variance: f64,
}

impl Spectrum {
    /// A still field with no spectral components or slope tail.
    #[must_use]
    pub fn still() -> Self {
        Self {
            long: Vec::new(),
            cascades: [160.0, 37.0, 9.0]
                .map(|length| Cascade::from_components(length, None, Vec::new())),
            tail_slope_variance: 0.0,
        }
    }

    /// Construct the fixed 192-component / three 256-square cascade profile.
    /// Quadrature uses 12,288 midpoints in log k across the long band. Short
    /// lattice weights are normalized to their band's integral.
    ///
    /// # Errors
    /// Rejects nonfinite or out-of-range physical inputs.
    pub fn build(forcing: &Forcing) -> Result<Self, SeaError> {
        Self::prepare(forcing, true)
    }

    /// The same long waves and lattices with nothing on the lattices, for a caller that has amplitudes
    /// of its own for them ([`Self::with_amplitudes`]).
    ///
    /// # Errors
    /// Rejects nonfinite or out-of-range physical inputs.
    pub fn long_waves(forcing: &Forcing) -> Result<Self, SeaError> {
        Self::prepare(forcing, false)
    }

    fn prepare(forcing: &Forcing, short: bool) -> Result<Self, SeaError> {
        forcing.validate()?;
        let wind = WindPeak::of(forcing);
        let lengths = [160.0, 37.0 * 1.001_f64.sqrt(), 9.0 * 1.003_f64.sqrt()];
        let edges = [
            SPLIT,
            PI * 256.0 / lengths[0],
            PI * 256.0 / lengths[1],
            PI * 256.0 / lengths[2],
        ];
        let long = long_components(forcing, wind);
        let cascades = std::array::from_fn(|band| {
            let length = lengths[band];
            let step = TAU / length;
            let mut modes = Vec::new();
            for zi in 0..255_u32 {
                for xi in 0..255_u32 {
                    let kx = (f64::from(xi) - 127.0) * step;
                    let kz = (f64::from(zi) - 127.0) * step;
                    let k = (kx * kx + kz * kz).sqrt();
                    if k >= edges[band] && k < edges[band + 1] {
                        let power = if short {
                            forcing.directional_density(wind, k, kz.atan2(kx)) / k.powi(2)
                                * step.powi(2)
                        } else {
                            0.0
                        };
                        modes.push(Component {
                            wave_vector: [kx, kz],
                            amplitude: (2.0 * power).sqrt(),
                            phase: phase([65_536_u32, 131_072, 196_608][band] + zi * 255 + xi),
                        });
                    }
                }
            }
            if !short {
                return Cascade::from_components(length, Some(TAU / edges[band]), modes);
            }
            let target = integrate(edges[band], edges[band + 1], 8192, |k| {
                forcing.density(wind, k)
            });
            let actual: f64 = modes.iter().map(|c| c.amplitude.powi(2) * 0.5).sum();
            let scale = if actual > 0.0 {
                (target / actual).sqrt()
            } else {
                0.0
            };
            for mode in &mut modes {
                mode.amplitude *= scale;
            }
            Cascade::from_components(length, Some(TAU / edges[band]), modes)
        });
        // The gravity-only spectrum's slope tail diverges logarithmically. A
        // declared 1 cm cutoff bounds this model; capillarity is outside it.
        let tail_slope_variance = if short {
            integrate(edges[3], TAU / 0.01, 4096, |k| {
                forcing.density(wind, k) * k * k
            })
        } else {
            0.0
        };
        Ok(Self {
            long,
            cascades,
            tail_slope_variance,
        })
    }

    /// Replace a prepared basis's amplitudes in long-band then cascade order.
    /// The worker sends powers over the wire without repeating static phase identities.
    ///
    /// # Errors
    /// Refuses invalid amplitudes, tail slope variance, or a mismatched component count.
    pub fn with_amplitudes(
        &self,
        amplitudes: &[f64],
        tail_slope_variance: f64,
    ) -> Result<Self, SeaError> {
        let count = self.long.len()
            + self
                .cascades
                .iter()
                .map(|band| band.components().len())
                .sum::<usize>();
        if amplitudes.len() != count
            || !tail_slope_variance.is_finite()
            || tail_slope_variance < 0.0
            || amplitudes
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(SeaError::InvalidInput);
        }
        let mut target = self.clone();
        let waves = target
            .long
            .iter_mut()
            .chain(target.cascades.iter_mut().flat_map(Cascade::components_mut));
        for (wave, &amplitude) in waves.zip(amplitudes) {
            wave.amplitude = amplitude;
        }
        target.tail_slope_variance = tail_slope_variance;
        Ok(target)
    }

    /// Height variance in the analytic long band and each of the three cascades.
    #[must_use]
    pub fn band_variances(&self) -> [f64; 4] {
        [
            self.long.iter().map(|c| 0.5 * c.amplitude.powi(2)).sum(),
            self.cascades[0].variance(),
            self.cascades[1].variance(),
            self.cascades[2].variance(),
        ]
    }

    fn same_basis(&self, other: &Self) -> bool {
        same_components(&self.long, &other.long)
            && self.cascades.iter().zip(&other.cascades).all(|(a, b)| {
                a.length().to_bits() == b.length().to_bits()
                    && a.longest_wavelength().map(f64::to_bits)
                        == b.longest_wavelength().map(f64::to_bits)
                    && same_components(a.components(), b.components())
            })
    }

    /// Total represented height variance, metres squared.
    pub fn variance(&self) -> f64 {
        let [long, outer, middle, inner] = self.band_variances();
        long + (outer + middle + inner)
    }

    /// Significant height, four times the height standard deviation.
    pub fn significant_height(&self) -> f64 {
        4.0 * self.variance().sqrt()
    }
}

fn phase(id: u32) -> f64 {
    // A linear phase in lattice indices only translates a coherent wave packet.
    // SplitMix64's avalanche makes neighboring modes independent, while retaining
    // exactly the same phase identities across forcing transitions and recipes.
    let mut bits = u64::from(id).wrapping_add(0x9e37_79b9_7f4a_7c15);
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    bits ^= bits >> 31;
    TAU * ((bits >> 11) as f64) * (1.0 / 9_007_199_254_740_992.0)
}

fn integrate(low: f64, high: f64, count: u32, f: impl Fn(f64) -> f64) -> f64 {
    let step = (high / low).ln() / f64::from(count);
    (0..count)
        .map(|i| f(low * ((f64::from(i) + 0.5) * step).exp()) * step)
        .sum()
}

fn same_components(a: &[Component], b: &[Component]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.wave_vector.map(f64::to_bits) == b.wave_vector.map(f64::to_bits)
                && a.phase.to_bits() == b.phase.to_bits()
        })
}

fn blend_components(
    value: &mut [Component],
    start: &[Component],
    target: &[Component],
    weight: f64,
) {
    for ((out, start), target) in value.iter_mut().zip(start).zip(target) {
        let power = start.amplitude.powi(2) * (1.0 - weight) + target.amplitude.powi(2) * weight;
        out.amplitude = power.sqrt();
    }
}

/// Phase-preserving power response `P(t)=target+(start-target)*exp(-t/tau)`.
/// Retargeting snapshots the current powers, so repeated changes are continuous.
#[derive(Debug)]
pub struct Transition {
    start: Arc<Spectrum>,
    target: Arc<Spectrum>,
    start_time: f64,
    response_seconds: f64,
}

impl Transition {
    /// Begin a response between two spectra with identical vector/phase identities.
    /// # Errors
    /// Rejects incompatible profiles, nonfinite time, or nonpositive response time.
    pub fn new(
        start: Spectrum,
        target: Spectrum,
        time: f64,
        response_seconds: f64,
    ) -> Result<Self, SeaError> {
        Self::from_shared(Arc::new(start), Arc::new(target), time, response_seconds)
    }

    /// Begin a response using prepared spectra whose allocations can be shared by readers.
    /// # Errors
    /// Rejects incompatible profiles, nonfinite time, or nonpositive response time.
    pub fn from_shared(
        start: Arc<Spectrum>,
        target: Arc<Spectrum>,
        time: f64,
        response_seconds: f64,
    ) -> Result<Self, SeaError> {
        if !time.is_finite()
            || !response_seconds.is_finite()
            || response_seconds <= 0.0
            || (!Arc::ptr_eq(&start, &target) && !start.same_basis(&target))
        {
            return Err(SeaError::InvalidInput);
        }
        Ok(Self {
            start,
            target,
            start_time: time,
            response_seconds,
        })
    }

    /// Powers reached when this response began.
    #[must_use]
    pub fn start(&self) -> &Spectrum {
        &self.start
    }

    /// Powers approached by this response.
    #[must_use]
    pub fn target(&self) -> &Spectrum {
        &self.target
    }

    /// Positive time constant of the exponential power response, in world seconds.
    #[must_use]
    pub fn response_seconds(&self) -> f64 {
        self.response_seconds
    }

    /// World time at which the start powers were sampled.
    #[must_use]
    pub fn effective_time(&self) -> f64 {
        self.start_time
    }

    /// Fraction of target power at an absolute world time.
    /// # Errors
    /// Rejects a nonfinite time.
    pub fn weight_at(&self, time: f64) -> Result<f64, SeaError> {
        if !time.is_finite() {
            return Err(SeaError::InvalidInput);
        }
        Ok(-(-((time - self.start_time).max(0.0)) / self.response_seconds).exp_m1())
    }

    /// Sample just the analytic components at the requested world time.
    /// # Errors
    /// Rejects a nonfinite time.
    pub fn long_at(&self, time: f64) -> Result<Vec<Component>, SeaError> {
        let weight = self.weight_at(time)?;
        let mut long = self.start.long.clone();
        blend_components(&mut long, &self.start.long, &self.target.long, weight);
        Ok(long)
    }

    /// Snapshot powers at an absolute time. Before the start, returns the start.
    /// # Errors
    /// Rejects a nonfinite time.
    pub fn at(&self, time: f64) -> Result<Spectrum, SeaError> {
        let weight = self.weight_at(time)?;
        let mut value = self.start.as_ref().clone();
        self.blend_into(&mut value, weight);
        Ok(value)
    }

    /// Blend into an existing spectrum without allocating or cloning a spectrum.
    /// The output must have the same component identities as this transition.
    /// # Errors
    /// Rejects nonfinite time or a different output profile, leaving the output unchanged.
    pub fn at_into(&self, time: f64, value: &mut Spectrum) -> Result<(), SeaError> {
        let weight = self.weight_at(time)?;
        if !value.same_basis(&self.start) {
            return Err(SeaError::InvalidInput);
        }
        self.blend_into(value, weight);
        Ok(())
    }

    fn blend_into(&self, value: &mut Spectrum, weight: f64) {
        blend_components(&mut value.long, &self.start.long, &self.target.long, weight);
        for ((out, a), b) in value
            .cascades
            .iter_mut()
            .zip(&self.start.cascades)
            .zip(&self.target.cascades)
        {
            blend_components(out.components_mut(), a.components(), b.components(), weight);
        }
        value.tail_slope_variance = self.start.tail_slope_variance * (1.0 - weight)
            + self.target.tail_slope_variance * weight;
    }
}
