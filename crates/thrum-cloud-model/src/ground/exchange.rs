//! Surface exchange in a shallow, ventilated layer. Evolve total water
//! and liquid-water temperature. At constant pressure their linear
//! combinations give the water and moist enthalpy of a mixture.

use super::{Affinity, Fog, Ground, Surface, radiation::GroundRadiation};
use crate::{Error, Sounding, front::moisture, smooth, unit};
use phase::{CP, Cooling, G, Mix};
pub use phase::{MistSample, MistSurface};

mod patch;
mod phase;
#[cfg(test)]
mod tests;
pub use patch::MistPatch;

/// Extra committed weather controls. Stored inside `State`, with no clock read.
#[derive(Clone, Debug, PartialEq)]
pub struct GroundState {
    amounts: Vec<f64>,
    targets: Vec<f64>,
    cooling: f64,
    moisture: f64,
    moisture_target: f64,
    visual_range: f64,
    range_target: f64,
    angstrom_exponent: f64,
    angstrom_target: f64,
    radiative_day: bool,
    authored_mist: bool,
    exchanges: Vec<Exchange>,
}

impl Default for GroundState {
    fn default() -> Self {
        Self {
            amounts: Vec::new(),
            targets: Vec::new(),
            cooling: 0.0,
            moisture: 0.0,
            moisture_target: 0.0,
            visual_range: 100_000.0,
            range_target: 100_000.0,
            angstrom_exponent: 0.0,
            angstrom_target: 0.0,
            radiative_day: true,
            authored_mist: false,
            exchanges: Vec::new(),
        }
    }
}

fn valid_ground_controls(amounts: &[f64], moisture: f64, range: f64) -> bool {
    amounts.iter().all(|&amount| unit(amount))
        && unit(moisture)
        && (3000.0..=300_000.0).contains(&range)
}

impl GroundState {
    /// Create ground controls for exactly the given table's rows.
    /// # Errors
    /// Rejects amounts/moisture outside 0..=1 or range outside 3..=300 km.
    pub fn new(amounts: Vec<f64>, moisture: f64, visual_range: f64) -> Result<Self, Error> {
        if !valid_ground_controls(&amounts, moisture, visual_range) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            targets: amounts.clone(),
            amounts,
            cooling: 0.0,
            moisture,
            moisture_target: moisture,
            visual_range,
            range_target: visual_range,
            ..Self::default()
        })
    }

    /// Set targets atomically without changing committed controls.
    /// # Errors
    /// Rejects a changed row count or invalid controls.
    pub fn set_targets(
        &mut self,
        amounts: &[f64],
        moisture: f64,
        visual_range: f64,
    ) -> Result<(), Error> {
        if amounts.len() != self.amounts.len()
            || !valid_ground_controls(amounts, moisture, visual_range)
        {
            return Err(Error::Invalid);
        }
        self.targets.copy_from_slice(amounts);
        self.moisture_target = moisture;
        self.range_target = visual_range;
        Ok(())
    }

    /// Fraction of row depth in use. Missing controls are absent.
    pub fn amount(&self, row: usize, radiative: bool) -> f64 {
        self.envelope(row, radiative)[0]
    }

    /// Local fractions of depth and peak optical density at world XZ.
    /// Their product tracks supply while the air lifts or settles.
    #[must_use]
    pub fn envelope_at(&self, row: usize, radiative: bool, world: [f64; 2]) -> [f64; 2] {
        self.at(row, radiative, world).0
    }

    pub(super) fn at(
        &self,
        row: usize,
        radiative: bool,
        world: [f64; 2],
    ) -> ([f64; 2], Option<MistSample>) {
        let parcel = self.surface_air(row);
        if radiative && let (Some(patch), Some(mut air)) = (self.mist_patch(row), parcel) {
            let [r, clear, a, b] = patch.column(world);
            if r > 0. {
                air.clearing_fraction = clear / r;
                air.dilution_curve = [a / r, b / r];
            }
            return (air.envelope(r), Some(air));
        }
        (self.envelope(row, radiative), parcel)
    }

    /// Maximum fractions of the row's depth and peak liquid concentration.
    /// For a resolved footprint these bound all its local envelopes.
    #[must_use]
    pub fn envelope(&self, row: usize, radiative: bool) -> [f64; 2] {
        let amount = if radiative && self.authored_mist {
            // The authored selection supplies low mist at sunset. Continuous
            // radiative cooling can deepen it, without turning a clear target into fog.
            self.amounts.get(row).copied().unwrap_or(0.0) * (0.57 + 0.43 * self.cooling)
        } else if radiative && self.radiative_day {
            if let Some(layer) = self.exchange(row) {
                return layer.envelope;
            }
            // Even saturated air needs finite cooling to condense. Warming
            // approaches zero asymptotically, so a zero threshold would leave
            // a positive amount throughout every clear saturated afternoon.
            smooth((self.cooling + 0.5 * self.moisture - 1.0) / 0.5)
        } else {
            self.amounts.get(row).copied().unwrap_or(0.0)
        };
        [amount; 2]
    }

    /// Whether the radiative response is enabled for rows marked radiative.
    pub fn radiative_day(&self) -> bool {
        self.radiative_day
    }

    /// Enable the radiative response of rows marked radiative.
    pub fn set_radiative_day(&mut self, enabled: bool) {
        self.radiative_day = enabled;
    }

    pub(crate) fn enable_authored_mist(&mut self) {
        self.authored_mist = true;
        self.radiative_day = true;
    }

    /// Integrated ground cooling in 0..=1.
    pub fn cooling(&self) -> f64 {
        self.cooling
    }

    /// Clear-air visual range, metres.
    pub fn visual_range(&self) -> f64 {
        self.visual_range
    }

    /// The committed Ångström exponent of clear-air aerosol.
    pub fn angstrom_exponent(&self) -> f64 {
        self.angstrom_exponent
    }

    /// Start the clear air at its prescribed spectral slope without a ramp.
    /// # Errors
    /// Rejects values outside 0..=2, including nonfinite values.
    pub fn with_angstrom_exponent(mut self, exponent: f64) -> Result<Self, Error> {
        self.set_angstrom_target(exponent)?;
        self.angstrom_exponent = exponent;
        Ok(self)
    }

    /// Set the clear-air aerosol's spectral target.
    /// # Errors
    /// Rejects values outside 0..=2, including nonfinite values.
    pub fn set_angstrom_target(&mut self, exponent: f64) -> Result<(), Error> {
        if !(0.0..=2.0).contains(&exponent) {
            return Err(Error::Invalid);
        }
        self.angstrom_target = exponent;
        Ok(())
    }

    pub(crate) fn ramp(&mut self, rate: f64) {
        for (v, t) in self.amounts.iter_mut().zip(&self.targets) {
            *v += (*t - *v).clamp(-rate, rate);
        }
        self.angstrom_exponent +=
            (self.angstrom_target - self.angstrom_exponent).clamp(-2.0 * rate, 2.0 * rate);
        self.moisture += (self.moisture_target - self.moisture).clamp(-rate, rate);
        self.visual_range +=
            (self.range_target - self.visual_range).clamp(-297_000.0 * rate, 297_000.0 * rate);
    }

    pub(crate) fn day(&mut self, ground: &Ground, dt: f64, sun: f64, state: crate::Parameters) {
        let p = ground.profile;
        let night = 1.0 - smooth((sun - p.twilight[0]) / (p.twilight[1] - p.twilight[0]));
        let calm = ground.calm(state.wind);
        // A closed sky removes this radiative source even at saturated
        // moisture; residual cooling would otherwise form fog under overcast.
        let target = night * (1.0 - state.coverage) * calm;
        let response = if target > self.cooling {
            p.cooling_seconds
        } else {
            p.warming_seconds / (0.25 + smooth(sun / 30.0))
        };
        self.advance_surface(ground, dt, state.wind, target, response);
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Exchange {
    index: usize,
    incoming: Mix,
    surface: MistSurface,
    fetch: f64,
    parcel: Mix,
    patch: Option<std::sync::Arc<MistPatch>>,
    sample: MistSample,
    envelope: [f64; 2],
    rise: f64,
}

impl Exchange {
    fn air(&self) -> patch::Air {
        patch::Air {
            surface: self.surface,
            incoming: self.incoming,
            parcel: self.parcel,
            sample: self.sample,
        }
    }

    fn advance(&mut self, row: Fog, seconds: f64, flow: [f64; 2], cooling: Cooling, end: f64) {
        let regional = self.air();
        if let Some(patch) = &mut self.patch {
            let mean =
                std::sync::Arc::make_mut(patch).advance(row, seconds, flow, cooling, end, regional);
            self.parcel = mean.parcel;
            self.turn(row, seconds, flow, mean.sample, mean.speeds, mean.peak);
            return;
        }
        let wind = flow[0].hypot(flow[1]).min(200.);
        let air = self.incoming;
        let (source, deficit) = match self.surface {
            MistSurface::Water(t) => (Mix::new(t, t), 0.),
            MistSurface::Ground(deficit) => (air, deficit),
        };
        // Bulk transfer speed in m/s. Free convection stirs the surface
        // even in still air. The 0.3 m/s residual represents gusts below
        // the resolution of the wind. Use a single transfer coefficient
        // for heat and moisture and a well mixed lower quarter of the row.
        let theta = air.dry + moisture::KELVIN;
        let free = G * row.depth * (source.dry - air.dry).max(0.) / theta;
        let speed = (wind * wind + 0.3 * 0.3 + free).sqrt();
        let contact = 0.0013 * speed;
        let surface_rate = contact / (0.25 * row.depth);
        // Renew with air from upwind and entrain some overlying air
        // as the plumes turn over. Unresolved ventilation takes 30 min.
        let buoyant = (free * contact).cbrt();
        let ventilation = wind / self.fetch + 0.12 * buoyant / row.depth + 1. / 1800.;
        let rate = surface_rate + ventilation;
        let target = air.toward(source, surface_rate / rate);
        self.parcel = self.parcel.toward(target, -(-seconds * rate).exp_m1());
        if deficit > 0. {
            self.parcel.dry -= deficit * cooling.transfer(seconds, surface_rate, rate);
        }
        let mut sample = self.parcel.adjust();
        sample.entrainment(self.parcel, air);
        let density = moisture::dry_density(sample.temperature, sample.vapour);
        let surface = source.dry - deficit * end;
        sample.sensible_flux = CP * density * contact * (surface - sample.temperature);
        let speed = |t: f64, s: f64| {
            let flux = contact * (s - t).max(0.);
            (row.depth * G * flux / (t + moisture::KELVIN)).cbrt()
        };
        // Integrate the convective velocity through the step. Heat and
        // water above are analytic. This displacement is a quadrature.
        let start = speed(
            self.sample.temperature,
            source.dry - deficit * cooling.initial,
        );
        let finish = speed(sample.temperature, surface);
        let supply = (sample.liquid_water / row.liquid_water).min(1.);
        self.turn(row, seconds, flow, sample, [start, finish], supply);
    }

    fn turn(
        &mut self,
        row: Fog,
        seconds: f64,
        flow: [f64; 2],
        mut sample: MistSample,
        [start, finish]: [f64; 2],
        supply: f64,
    ) {
        self.rise = (self.rise + seconds * f64::midpoint(start, finish)).min(f64::MAX);
        let wind = flow[0].hypot(flow[1]).min(200.);
        // Differential advection. Carry the shear through changes of
        // wind, mixing it away over one local overturning time. Bound
        // the calm limit with the same unresolved gust speed.
        let shear = 0.14 * wind.hypot(0.3);
        let speed = shear.hypot(finish);
        let lifetime = row.depth / speed;
        let mix = -(-seconds / lifetime).exp_m1();
        let convection = (finish / speed).powi(2);
        sample.convective = self.sample.convective + (convection - self.sample.convective) * mix;
        sample.shear = std::array::from_fn(|i| {
            let stable = flow[i].clamp(-200., 200.) * 0.12 * lifetime;
            self.sample.shear[i] + (stable - self.sample.shear[i]) * mix
        });
        self.sample = sample;
        self.envelope = sample.envelope(supply);
    }
}

impl GroundState {
    /// Drive one rolling, radiative row from the air over a surface.
    /// `fetch` is the upwind distance in metres over that surface.
    /// The first call starts clear at the incoming temperature and dew
    /// point. Later changes retain the local heat and water reservoirs.
    /// Call [`crate::State::step_day`] with the same ground table to evolve
    /// all active rows under the true Sun, using the weather clock.
    ///
    /// # Errors
    /// Refuses a missing or incompatible row, an inactive radiative day,
    /// the authored mist preset, an invalid sounding,
    /// fetch outside 0.1..=200000 m, water temperature outside 0..=45 °C
    /// or full surface cooling outside 0..=20 K.
    pub fn set_surface_air(
        &mut self,
        ground: &Ground,
        row: usize,
        air: Sounding,
        surface: MistSurface,
        fetch: f64,
    ) -> Result<(), Error> {
        let fog = ground.rows().get(row).ok_or(Error::Invalid)?;
        let compatible = match surface {
            MistSurface::Water(t) => (0.0..=45.).contains(&t) && fog.affinity != Affinity::Land,
            MistSurface::Ground(d) => (0.0..=20.).contains(&d) && fog.affinity != Affinity::Water,
        };
        if !compatible
            || !air.valid()
            || !(0.1..=200_000.).contains(&fetch)
            || ground.heat_flux.is_none()
            || !fog.radiative
            || !(0.05..=250.).contains(&fog.depth)
            || fog.liquid_water <= 0.
        {
            return Err(Error::Invalid);
        }
        if self.authored_mist || !self.radiative_day {
            return Err(Error::Invalid);
        }
        let incoming = Mix::new(air.temperature, air.dew_point);
        if let Some(local) = self.exchanges.iter_mut().find(|f| f.index == row) {
            local.incoming = incoming;
            local.fetch = fetch;
            local.surface = surface;
        } else {
            self.exchanges.push(Exchange {
                index: row,
                incoming,
                surface,
                fetch,
                parcel: incoming,
                patch: None,
                sample: incoming.adjust(),
                envelope: [0.; 2],
                rise: 0.,
            });
        }
        Ok(())
    }

    /// The evolving parcel for this row, including liquid in excess
    /// of its authored maximum. Returns None for unforced rows or
    /// while the radiative response is disabled. Switching back retains
    /// the weather that evolved while prescribed amounts were shown.
    #[must_use]
    pub fn surface_air(&self, row: usize) -> Option<MistSample> {
        self.exchange(row).map(|p| p.sample)
    }

    fn exchange(&self, row: usize) -> Option<&Exchange> {
        if !self.radiative_day || self.authored_mist {
            return None;
        }
        self.exchanges.iter().find(|f| f.index == row)
    }

    pub(super) fn rise(&self, row: usize) -> Option<f64> {
        self.exchange(row).map(|p| p.rise)
    }

    fn advance_surface(
        &mut self,
        ground: &Ground,
        dt: f64,
        wind: [f64; 2],
        target: f64,
        response: f64,
    ) {
        if dt == 0. {
            return;
        }
        let cooling = Cooling {
            initial: self.cooling,
            target,
            response,
        };
        let end = self.cooling + (target - self.cooling) * (-(-dt / response).exp_m1());
        for layer in &mut self.exchanges {
            if let Some(row) = ground.rows().get(layer.index)
                && row.radiative
                && row.liquid_water > 0.
                && (0.05..=250.).contains(&row.depth)
                && ground.heat_flux.is_some()
            {
                layer.advance(*row, dt, wind, cooling, end);
            }
        }
        self.cooling = end;
    }
}

impl GroundState {
    /// Resolve an existing surface exchange on the terrain footprint.
    /// Call again when the wet area changes. The same lattice retains
    /// the moving air. Remapping onto a different lattice is refused.
    /// Use `Affinity::Any` to let moisture cross the shoreline.
    ///
    /// # Errors
    /// Requires a live surface exchange and a finite surface span in
    /// 0.1..=200000 m per axis.
    pub fn resolve_surface_air(&mut self, row: usize, surface: &Surface) -> Result<(), Error> {
        if self.exchange(row).is_none() {
            return Err(Error::Invalid);
        }
        let layer = self
            .exchanges
            .iter_mut()
            .find(|p| p.index == row)
            .ok_or(Error::Invalid)?;
        let air = layer.air();
        MistPatch::resolve(
            &mut layer.patch,
            surface,
            air,
            layer.envelope[0] * layer.envelope[1],
        )
    }

    /// Spatial supply for this row. Absent for a regional parcel.
    #[must_use]
    pub fn mist_patch(&self, row: usize) -> Option<&MistPatch> {
        self.exchange(row)?.patch.as_deref()
    }
}

impl GroundState {
    pub(crate) fn radiation(
        &mut self,
        ground: &Ground,
        dt: f64,
        wind: [f64; 2],
        flux: GroundRadiation,
    ) -> Result<(), Error> {
        if !dt.is_finite() || dt < 0. {
            return Err(Error::Invalid);
        }
        let target = flux.balance(ground.calm(wind))?;
        let p = ground.profile;
        let response = if target > self.cooling {
            p.cooling_seconds
        } else {
            p.warming_seconds
        };
        // A surplus of solar heat can exhaust the cold reservoir before
        // this interval ends. Solve for that instant before applying the
        // remaining exchange at ambient temperature. Clamping the target
        // instead would discard all sensitivity to the size of the surplus.
        let until = if target < 0. {
            response * (self.cooling / -target).ln_1p()
        } else {
            dt
        };
        self.advance_surface(ground, dt.min(until), wind, target, response);
        if until < dt {
            self.cooling = 0.;
            self.advance_surface(ground, dt - until, wind, 0., response);
        }
        self.cooling = self.cooling.max(0.);
        Ok(())
    }
}
