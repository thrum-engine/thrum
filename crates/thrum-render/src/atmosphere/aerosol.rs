//! Aerosol optics shared by CPU solar transport and the optional GPU extinction record.
use super::spectrum;
use crate::error::RenderError;

/// The Earth profile's aerosol at ground level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aerosol {
    extinction_550_per_m: f32,
    angstrom_exponent: f32,
    /// The share of the light it intercepts that it scatters rather than absorbs.
    scattered: f32,
    /// How strongly it scatters forward: the mean cosine of its scattering angle.
    asymmetry: f32,
}

/// Extinction by the profile's own molecules at 550 nm and sea level, in inverse metres.
pub(super) const CLEAN_AIR_550_PER_M: f32 = spectrum::EARTH.rayleigh[4];

impl Default for Aerosol {
    fn default() -> Self {
        Self {
            extinction_550_per_m: spectrum::EARTH.mie_extinction,
            angstrom_exponent: 0.0,
            scattered: Self::PROFILE_SCATTERED,
            asymmetry: Self::PROFILE_ASYMMETRY,
        }
    }
}

impl Aerosol {
    /// The Earth profile's sooty aerosol, which dulls a hazy horizon.
    const PROFILE_SCATTERED: f32 = spectrum::EARTH.mie_scattering / spectrum::EARTH.mie_extinction;
    const PROFILE_ASYMMETRY: f32 = 0.8;
    /// Clean continental aerosol, whose haze brightens the horizon all round.
    const CLEAN_SCATTERED: f32 = 0.97;
    const CLEAN_ASYMMETRY: f32 = 0.65;

    /// Clear air after rain or over high ground: about 100 km of visual range.
    pub const CLEAR: Self = Self::with_visual_range(100_000.0);
    /// Ordinary fair-weather air: about 60 km of visual range. The air of a new scene.
    pub const ORDINARY: Self = Self::with_visual_range(60_000.0);
    /// Summer haze: about 30 km of visual range.
    pub const HAZY: Self = Self::with_visual_range(30_000.0);

    /// Continental aerosol that, with clean air, leaves 2% contrast at `metres`.
    /// Molecules alone leave it at 330 km, the most this gives.
    #[must_use]
    pub const fn with_visual_range(metres: f32) -> Self {
        let aerosol = 3.912 / metres - CLEAN_AIR_550_PER_M;
        Self {
            extinction_550_per_m: if aerosol > 0.0 { aerosol } else { 0.0 },
            angstrom_exponent: 1.3,
            scattered: Self::CLEAN_SCATTERED,
            asymmetry: Self::CLEAN_ASYMMETRY,
        }
    }

    /// Construct aerosol from extinction at 550 nm in inverse metres and an
    /// Ångström exponent in 0–2.
    ///
    /// # Errors
    /// Returns invalid lighting for negative or nonfinite extinction or an
    /// exponent outside the supported range.
    pub fn new(extinction_550_per_m: f32, angstrom_exponent: f32) -> Result<Self, RenderError> {
        if !extinction_550_per_m.is_finite()
            || extinction_550_per_m < 0.0
            || !(0.0..=2.0).contains(&angstrom_exponent)
        {
            return Err(RenderError::InvalidLighting);
        }
        Ok(Self {
            extinction_550_per_m,
            angstrom_exponent,
            scattered: Self::PROFILE_SCATTERED,
            asymmetry: Self::PROFILE_ASYMMETRY,
        })
    }

    pub(super) fn extinction_at(self, wavelength_nm: f32) -> f32 {
        self.extinction_550_per_m * (wavelength_nm / 550.0).powf(-self.angstrom_exponent)
    }

    pub(super) fn band_extinction(self) -> [f32; 8] {
        spectrum::WAVELENGTHS_NM.map(|wavelength| self.extinction_at(wavelength))
    }

    /// Aerosol-dependent charts are ready in the first submitted frame
    /// carrying a changed aerosol.
    pub const CHART_LAG_FRAMES: u32 = 1;
}

impl Aerosol {
    pub(super) fn scattered(self) -> f32 {
        self.scattered
    }
    pub(super) fn asymmetry(self) -> f32 {
        self.asymmetry
    }
}
