//! Energy at a surface exchanging heat with a shallow layer of air.
use crate::{Error, Sounding, front::moisture};

const SIGMA: f64 = 5.670_374_419e-8;

/// Net radiative fluxes at a horizontal surface, in W/m². The
/// reference and sky losses are evaluated with the surface at air
/// temperature. The response to a colder surface is integrated
/// separately. All quantities belong to the same weather interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundRadiation {
    /// Positive net outward thermal flux in the clear reference sky.
    pub clear_loss: f64,
    /// Net outward thermal flux after accounting for the visible sky.
    pub sky_loss: f64,
    /// Incoming shortwave flux after sky attenuation and surface albedo.
    pub absorbed_sun: f64,
}

impl GroundRadiation {
    /// Approximate the longwave terms for a low liquid cloud. Supply its
    /// base above the receiver in metres, hemispheric emissivity weighted
    /// by projected solid angle (0 to 1) and the separate absorbed solar
    /// flux in W/m². Clear openings have zero cloud emissivity.
    ///
    /// # Errors
    /// Rejects invalid air, base, emissivity or solar input, and conditions
    /// outside the range of the clear-sky emissivity fit.
    pub fn low_cloud(
        air: Sounding,
        base: f64,
        emissivity: f64,
        absorbed_sun: f64,
    ) -> Result<Self, Error> {
        if !air.valid() || !(0.0..=air.cap).contains(&base) || !(0.0..=1.0).contains(&emissivity) {
            return Err(Error::Invalid);
        }
        let t = air.temperature + moisture::KELVIN;
        let pressure_hpa = moisture::vapour(air.dew_point + moisture::KELVIN) / 100.;
        // Brutsaert (1975), clear-sky emissivity with vapour pressure
        // in hPa and absolute temperature in K.
        let clear = 1.24 * (pressure_hpa / t).powf(1. / 7.);
        let clear_loss = SIGMA * t.powi(4) * (1. - clear);
        let base_temperature = t - air.lapse_rate * base * 0.001;
        let covered = SIGMA * (t.powi(4) - base_temperature.powi(4));
        // In the covered fraction keep at least the emission of the
        // intervening air. A high, cold layer may have little effect.
        let sky_loss = clear_loss - emissivity * (clear_loss - covered).max(0.);
        let flux = Self {
            clear_loss,
            sky_loss,
            absorbed_sun,
        };
        flux.balance(1.)?;
        Ok(flux)
    }

    pub(super) fn balance(self, calm: f64) -> Result<f64, Error> {
        let target = (calm * self.sky_loss - self.absorbed_sun) / self.clear_loss;
        if !self.clear_loss.is_finite()
            || self.clear_loss <= 0.
            || self.absorbed_sun < 0.
            || !target.is_finite()
        {
            return Err(Error::Invalid);
        }
        Ok(target.min(1.))
    }
}
