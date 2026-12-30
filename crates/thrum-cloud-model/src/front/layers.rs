//! Compose optional layers on a checked sounding. Only the front decides which may coexist.
use super::{
    ElevatedLayer, Front, IceFeed, Inversion, Marine, Overrun, Ridge, RidgeLayer, cirrus,
    deck::{self, Lift},
    mixed,
};
use crate::Error;

impl Front {
    /// Add shallow, thermally driven convection. The mixed depth is in metres
    /// and the kinematic surface buoyancy flux in m²/s³. Zero flux switches
    /// it off. A layer too dry to reach condensation stays clear.
    ///
    /// # Errors
    /// Refuses depths outside 400..=3600 m or above the sounding cap, and
    /// buoyancy fluxes outside 0..=0.04 m²/s³.
    pub fn with_mixed_layer(mut self, depth: f64, flux: f64) -> Result<Self, Error> {
        self.supply = mixed::Supply::surface(self.seed, self.air, self.shear, depth, flux)?;
        Ok(self)
    }

    /// Maximum number of simultaneous supports from this source's
    /// mixed layer. Independent of the current heat and humidity.
    #[must_use]
    pub fn mixed_parcel_capacity(&self) -> usize {
        self.supply.as_ref().map_or(0, mixed::Supply::capacity)
    }

    /// Mix an elevated layer. Replaces surface mixing and preserves the
    /// independently advected ice and convective line.
    ///
    /// # Errors
    /// Rejects an inverted layer, unsupported wind, humidity, depth or flux.
    pub fn with_elevated_layer(mut self, air: ElevatedLayer) -> Result<Self, Error> {
        self.supply = mixed::Supply::elevated(self.seed, self.air.cap, air)?;
        Ok(self)
    }

    /// Supply upper ice independently of low-level convection. Give the
    /// layer depth in metres and the peak vertical optical depth. A warm
    /// cap or zero coverage leaves no ice.
    ///
    /// # Errors
    /// Refuses layers thicker than 3 km or half the sounding, depths below
    /// 100 m, and optical depths outside the thin-cloud range (0 to 1).
    pub fn with_cirrus(mut self, depth: f64, optical_depth: f64) -> Result<Self, Error> {
        self.ice = cirrus::Source::new(self.seed, self.air, depth, optical_depth)?;
        Ok(self)
    }

    /// Set the fraction of the current cirrus extinction carried by smooth
    /// hexagonal columns. This changes angular scattering at fixed ice water
    /// path. It has no effect in a clear column. A new ice supply starts rough.
    ///
    /// # Errors
    /// Rejects non-finite shares and fractions outside zero through one.
    pub fn with_smooth_ice_columns(mut self, fraction: f64) -> Result<Self, Error> {
        cirrus::Source::smooth(self.ice.as_mut(), fraction)?;
        Ok(self)
    }

    /// Feed a finite ice layer with a prescribed water path. A warm cap
    /// leaves the upper air clear. Replaces any ambient cirrus.
    ///
    /// # Errors
    /// Requires a stratified column. Refuses unsupported profiles. Accepts up to 24 g/m²
    /// of ice, a 1 to 500 km radius and the depth range of [Self::with_cirrus].
    pub fn with_ice_feed(mut self, feed: IceFeed) -> Result<Self, Error> {
        if self.has_cold_pool() {
            return Err(Error::Invalid);
        }
        self.ice = cirrus::Source::from_feed(self.seed, self.air, feed)?;
        Ok(self)
    }

    /// Lift this air over an advancing cold wedge. Requires a stratified
    /// column. The air must move faster than the wedge to keep condensing.
    ///
    /// # Errors
    /// Refuses a cold pool, non-unit direction, slope above 1 in 30,
    /// a ceiling above the cap or unsupported speed, reach or humidity.
    pub fn with_overrun(self, front: Overrun) -> Result<Self, Error> {
        let [x, z] = front.normal;
        if !(0.999_999..=1.000_001).contains(&x.hypot(z))
            || !(0.0..=50.).contains(&front.speed)
            || !(0.0..=1.0 / 30.0).contains(&front.slope)
            || !(500.0..=self.air.cap).contains(&front.ceiling)
            || !(0.0..=60.).contains(&front.below)
            || !(-1e6..=1e6).contains(&front.offset)
        {
            return Err(Error::Invalid);
        }
        self.lift(Lift::Overrun(front))
    }

    fn lift(mut self, mode: Lift) -> Result<Self, Error> {
        if self.has_cold_pool() {
            return Err(Error::Invalid);
        }

        self.deck = Some(deck::Supply::new(self.seed, mode));
        Ok(self)
    }

    /// Number of horizontal grids per field sample for the lifted layers.
    pub fn deck_layers(&self) -> u8 {
        self.deck.as_ref().map_or(0, deck::Supply::layers)
    }

    /// True when a lifted layer supplies cloud in place of a convective line.
    pub fn has_deck(&self) -> bool {
        self.deck.is_some()
    }

    /// Form fog or low stratus as surface cooling gives way to heating.
    /// The daytime heat supply follows a half-sine over twelve hours.
    ///
    /// # Errors
    /// Requires stratified air, a 15..250 m depth under the cap, at
    /// most 6 K cooling, a finite sunrise within a day of time zero
    /// and a peak flux between 0 and 450 W/m².
    pub fn with_inversion(self, layer: Inversion) -> Result<Self, Error> {
        if !(15.0..=250.0).contains(&layer.depth)
            || layer.depth * 2.0 > self.air.cap
            || !(0.0..=6.0).contains(&layer.cooling)
            || !(-86400.0..=86400.0).contains(&layer.sunrise)
            || !(0.0..=450.0).contains(&layer.heat)
        {
            return Err(Error::Invalid);
        }
        self.lift(Lift::Inversion(layer))
    }

    /// Form a boundary deck and organised convective rolls across a coast.
    /// Wind transport comes from the current weather state.
    ///
    /// # Errors
    /// Requires stratified air, a depth of 300..3000 m below the cap,
    /// a unit normal and finite, supported heat and wind difference.
    pub fn with_marine_layer(self, layer: Marine) -> Result<Self, Error> {
        let [nx, nz] = layer.inland;
        if !(300.0..=3000.0).contains(&layer.depth)
            || layer.depth * 1.6 > self.air.cap
            || !(0.999_999..=1.000_001).contains(&nx.hypot(nz))
            || !(-1e6..=1e6).contains(&layer.coast)
            || !(0.0..=450.0).contains(&layer.heat)
            || !(0.0..=450.0).contains(&layer.contrast)
            || !(0.0..=40.0).contains(&layer.shear)
        {
            return Err(Error::Invalid);
        }
        self.lift(Lift::Marine(layer))
    }

    /// Set the moisture band between the wave maximum and the next node.
    /// It shares the ridge and wind with the lower air.
    ///
    /// # Errors
    /// Requires a ridge, finite deficit of 0..60 K and an upstream level
    /// above the main layer with clearance for the lift under the cap.
    pub fn with_upper_ridge_layer(mut self, layer: RidgeLayer) -> Result<Self, Error> {
        self.deck
            .as_mut()
            .ok_or(Error::Invalid)?
            .upper(self.air.cap, layer)?;
        Ok(self)
    }

    /// Force a cap and lee wave with the same moist flow.
    ///
    /// # Errors
    /// Requires stratified air, a finite ridge in the active site,
    /// a unit normal and a moist layer below the sounding's upper cap.
    pub fn with_ridge(self, ridge: Ridge) -> Result<Self, Error> {
        let [nx, nz] = ridge.across;
        if !(0.999_999..=1.000_001).contains(&nx.hypot(nz))
            || !ridge.summit.iter().all(|v| v.abs() <= 8000.)
            || !(0.0..=5000.0).contains(&ridge.elevation)
            || !(100.0..=2500.0).contains(&ridge.height)
            || !(300.0..=5000.0).contains(&ridge.width)
            || !(800.0..=36000.0).contains(&ridge.length)
            || !(1.5 * ridge.height..=self.air.cap - ridge.elevation - 2.0 * ridge.height)
                .contains(&ridge.level)
            || !(1000.0..=1e6).contains(&ridge.supply)
        {
            return Err(Error::Invalid);
        }
        self.lift(Lift::Ridge(ridge, None))
    }
}
