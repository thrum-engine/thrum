//! Transit of an even shower from its source to a level receiver.

use crate::{RainError, Raindrop, marshall_palmer};
use std::collections::VecDeque;

const CLASSES: usize = 77;

#[derive(Clone, Debug)]
struct Stream {
    diameter_mm: f64,
    delay: usize,
    fraction: f64,
    flux: f64,
}

/// Delay uniform rain supplied overhead until it lands. Each diameter
/// travels at its terminal speed. There is no wind shear or evaporation
/// in this column. A game with measured rainfall at the ground can use
/// that rate directly in [`crate::Rain`].
#[derive(Clone, Debug)]
pub struct RainFlight {
    step: f64,
    streams: [Stream; CLASSES],
    queued: VecDeque<f64>,
    previous: f64,
}

impl RainFlight {
    /// A column of `height` metres at a fixed tick in seconds. Initially
    /// dry. Use [`Self::steady`] to enter a shower already in progress.
    ///
    /// # Errors
    /// Requires a finite nonnegative height and a finite positive step.
    /// The slowest stream must cross the column in at most 16,384 ticks.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "77 diameters and a finite delay bounded before allocation"
    )]
    pub fn new(height: f64, step: f64) -> Result<Self, RainError> {
        if !height.is_finite() || height < 0. || !step.is_finite() || step <= 0. {
            return Err(RainError::Input("invalid rainfall column"));
        }
        let delay = |d: f64| {
            height
                / Raindrop {
                    diameter: d * 0.001,
                }
                .speed()
                / step
        };
        if delay(0.35) > 16384. {
            return Err(RainError::Input("rain flight exceeds 16384 ticks"));
        }
        // Midpoints of 0.1 mm classes from 0.3 to 8 mm. Split each
        // arrival between its two neighbouring ticks, retaining the
        // exact first moment even for flights shorter than one tick.
        let streams = std::array::from_fn(|i| {
            let diameter_mm = (3.5 + f64::from(i as u8)) * 0.1;
            let ticks = delay(diameter_mm);
            Stream {
                diameter_mm,
                delay: ticks.floor() as usize,
                fraction: ticks.fract(),
                flux: 0.,
            }
        });
        let queued = VecDeque::from(vec![0.; streams[0].delay + 2]);
        Ok(Self {
            step,
            streams,
            queued,
            previous: 0.,
        })
    }

    fn set_rate(&mut self, flux: f64) -> Result<(), RainError> {
        let rate = 3600. * flux;
        if flux < 0. || !rate.is_finite() {
            return Err(RainError::Input("invalid source flux"));
        }
        if flux.to_bits() == self.previous.to_bits() {
            return Ok(());
        }
        // Marshall-Palmer gives a count. Weight it by the mass of one
        // drop and normalise so the source alone sets the total water.
        let weights = self
            .streams
            .each_ref()
            .map(|s| marshall_palmer(rate, s.diameter_mm) * s.diameter_mm.powi(3));
        let sum: f64 = weights.iter().sum();
        if sum == 0. && flux > 0. {
            return Err(RainError::Input("source flux below drop resolution"));
        }
        for (stream, weight) in self.streams.iter_mut().zip(weights) {
            stream.flux = if sum > 0. { flux * (weight / sum) } else { 0. };
        }
        self.previous = flux;
        Ok(())
    }

    /// Fill the air as if an overhead flux in kg/m²/s had been steady
    /// for the entire descent. Replaces any drops already in flight.
    ///
    /// # Errors
    /// Rejects negative, nonfinite or unrepresentable source rates.
    pub fn steady(&mut self, flux: f64) -> Result<(), RainError> {
        self.set_rate(flux)?;
        for q in &mut self.queued {
            *q = 0.;
        }
        for stream in &self.streams {
            for q in self.queued.iter_mut().take(stream.delay) {
                *q += stream.flux;
            }
            self.queued[stream.delay] += stream.fraction * stream.flux;
        }
        Ok(())
    }

    /// Advance one world tick. Both the supplied flux and the returned
    /// landing flux are in kg/m²/s. Keep advancing with zero after a cut.
    ///
    /// # Errors
    /// Rejects invalid source rates without consuming the tick.
    pub fn advance(&mut self, flux: f64) -> Result<f64, RainError> {
        self.set_rate(flux)?;
        if flux > 0. {
            for stream in &self.streams {
                self.queued[stream.delay] += stream.flux * (1. - stream.fraction);
                self.queued[stream.delay + 1] += stream.flux * stream.fraction;
            }
        }
        let landed = self.queued.pop_front().unwrap_or_default();
        self.queued.push_back(0.);
        Ok(landed)
    }

    /// Water still in the air above each square metre in kg/m².
    pub fn airborne(&self) -> f64 {
        self.step * self.queued.iter().sum::<f64>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_showers_keep_every_drop_and_the_same_mean_arrival_time() {
        let run = |hz: u32| {
            let dt = 1. / f64::from(hz);
            let mut column = RainFlight::new(3.18, dt).unwrap();
            let mut supplied = 0.;
            let mut landed = 0.;
            let mut moment = 0.;
            for tick in 0..hz * 7 {
                let t = f64::from(tick) * dt;
                let rate = if tick < hz {
                    95.
                } else if (2 * hz..3 * hz).contains(&tick) {
                    16.
                } else {
                    0.
                };
                let flux = rate / 3600.;
                let arrival = column.advance(flux).unwrap();
                supplied += flux * dt;
                landed += arrival * dt;
                moment += (arrival - flux) * t * dt;
                assert!((landed + column.airborne() - supplied).abs() < 1e-12);
                if t < 0.29 {
                    assert_eq!(arrival, 0.);
                }
                if (1.01..1.30).contains(&t) {
                    assert!(arrival > 0.02);
                }
            }
            assert_eq!(column.airborne(), 0.);
            moment / landed
        };
        let mean = run(60);
        assert!((0.35..0.85).contains(&mean));
        for hz in [30, 48, 120] {
            assert!((run(hz) - mean).abs() < 1e-12);
        }
    }

    #[test]
    fn a_steady_column_drains_gradually_and_invalid_inputs_preserve_its_contents() {
        let rate = 60. / 3600.;
        let mut column = RainFlight::new(3.18, 1. / 60.).unwrap();
        column.steady(rate).unwrap();
        let held = column.airborne();
        assert!((column.advance(rate).unwrap() - rate).abs() < 1e-12);
        assert!((column.airborne() - held).abs() < 1e-12);
        let mut expected = column.clone();
        assert!(column.advance(-1.).is_err());
        assert!(column.steady(f64::NAN).is_err());
        let mut tail = 0.;
        let mut last = rate;
        let mut changes = 0;
        for _ in 0..240 {
            let drop = column.advance(0.).unwrap();
            assert_eq!(drop.to_bits(), expected.advance(0.).unwrap().to_bits());
            assert!(drop <= last + 1e-12);
            changes += usize::from(drop < last - 1e-6);
            tail += drop / 60.;
            last = drop;
        }
        assert!(changes > 10);
        assert!((tail - held).abs() < 1e-12);
    }

    #[test]
    fn ground_input_lands_immediately_and_bad_columns_are_refused() {
        let mut direct = RainFlight::new(0., 1. / 60.).unwrap();
        assert!((direct.advance(0.01).unwrap() - 0.01).abs() < 1e-12);
        assert_eq!(direct.airborne(), 0.);
        for (height, step) in [
            (-1., 1.),
            (f64::INFINITY, 1.),
            (3., 0.),
            (1., f64::NAN),
            (1., 1e-9),
        ] {
            assert!(RainFlight::new(height, step).is_err());
        }
    }
}
