//! Condensation in a lifted moist layer. Sample the horizontal forcing
//! once per column. Both the vertical profile at a point and the packed
//! field follow this surface through the same weather tick.
mod boundary;
mod grid;
mod ridge;
mod rolls;

use super::sounding::Sounding;
use crate::{Error, State, smooth};
pub use boundary::{Inversion, Marine};
pub use grid::Deck;
use grid::{Axis, Patches};
pub use ridge::{Ridge, RidgeLayer};

/// A wedge of cool air below the moving warm air of the column.
/// The leading line at time t satisfies n·xz = offset + speed*t.
/// The cold sector lies ahead of that line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overrun {
    /// Horizontal direction of propagation, unit length.
    pub normal: [f64; 2],
    /// Initial position along that direction in metres.
    pub offset: f64,
    /// Ground-relative advance in metres per second.
    pub speed: f64,
    /// Height gained per horizontal metre over the cold sector.
    pub slope: f64,
    /// Limit of the moist layer, metres above the datum.
    pub ceiling: f64,
    /// Temperature minus dew point in the cooler air underneath, kelvin.
    pub below: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Lift {
    Overrun(Overrun),
    Inversion(Inversion),
    Marine(Marine),
    Ridge(Ridge, Option<RidgeLayer>),
}

#[derive(Clone, Debug)]
pub(super) struct Supply {
    lift: Lift,
    // Periodic, advected perturbations to parcel lift and moisture.
    patches: Patches,
}

pub(super) fn sample(
    supply: Option<&Supply>,
    air: Sounding,
    seed: u32,
    state: &State,
    deck: &mut Deck,
) {
    deck.reset();
    let Some(supply) = supply else {
        return;
    };
    deck.travel = state.travel();
    deck.axis = supply.axis();
    deck.mixing = 1.;
    let base = air.base();
    let f = match supply.lift {
        Lift::Inversion(layer) => {
            deck.scale = layer.depth;
            return layer.columns(&supply.patches, deck, state, base);
        }
        Lift::Marine(layer) => {
            let w = layer.velocity(layer.heat + layer.contrast);
            deck.mixing = smooth(w / 1.1);
            deck.scale = layer.depth;
            return layer.columns(&supply.patches, deck, state, base, seed);
        }
        Lift::Ridge(ridge, extra) => {
            deck.scale = ridge.height;
            return ridge.columns(&supply.patches, deck, state, air, extra);
        }
        Lift::Overrun(f) => f,
    };
    let controls = state.parameters();
    let [nx, nz] = f.normal;
    let relative = nx * controls.wind[0] + nz * controls.wind[1] - f.speed;
    let ascent = f.slope * relative.max(0.);
    let position = f.offset + state.time() * f.speed;
    let moisture = smooth(controls.coverage);
    // Ventilated small drops lose squared radius in proportion
    // to the saturation deficit. Use a single representative size
    // with 290 m fall length in completely dry air.
    deck.evaporation = (1.0 - (-0.066 * f.below).exp()) / 290.0;
    deck.scale = f.ceiling;
    let retention = ascent / (ascent + 0.07);
    let profile = |x: f64, z: f64, [lift, humidity]: [f64; 2], _| {
        let rise = (nx * x + nz * z - position).max(0.) * f.slope;
        let floor = (rise + base - 240. * lift - 155. * humidity).max(0.);
        let top = f.ceiling + 185. * lift;
        let depth = (top - floor).max(0.);
        // A dilute column with an effective condensate gradient
        // of 0.18 g/m³ per km. Shed excess condensate as rain once
        // a column supports sustained coalescence.
        let condensate = moisture * retention * depth * 0.00018 * (1.0 + 0.64 * humidity);
        let peak = 0.52 * smooth(condensate / 0.145).sqrt();
        let falling = 0.65 * smooth((condensate - 0.125) / 0.28);
        [floor, top, peak, falling]
    };
    supply.patches.sample(deck, profile);
}

impl Supply {
    pub(super) fn new(seed: u32, lift: Lift) -> Self {
        Self {
            lift,
            patches: Patches::new(seed, matches!(lift, Lift::Ridge(..))),
        }
    }

    pub(super) fn layers(&self) -> u8 {
        match self.lift {
            Lift::Ridge(_, extra) => 2 + u8::from(extra.is_some()),
            _ => 1,
        }
    }

    pub(super) fn upper(&mut self, cap: f64, layer: RidgeLayer) -> Result<(), Error> {
        let Lift::Ridge(ridge, upper) = &mut self.lift else {
            return Err(Error::Invalid);
        };
        let limit = (2. * ridge.level).min(cap - ridge.elevation - 2. * ridge.height);
        if !(layer.level > ridge.level
            && layer.level < limit
            && (0.0..=60.).contains(&layer.deficit))
        {
            return Err(Error::Invalid);
        }
        *upper = Some(layer);

        Ok(())
    }

    fn axis(&self) -> Axis {
        let width = match self.lift {
            Lift::Overrun(_) => 96000.,
            Lift::Ridge(f, _) => (f.width * 32.).clamp(24000., 72000.),
            Lift::Inversion(f) => (f.depth * 64.).clamp(1600., 10000.),
            Lift::Marine(f) => (f.depth * 32.).clamp(12000., 56000.),
        };
        let local = width * 0.5;
        let radius = match self.lift {
            Lift::Overrun(_) | Lift::Marine(_) => 340_000.,
            _ => local,
        };
        Axis { radius, local }
    }
    pub(super) fn bounds(&self, base: f64) -> [[f64; 3]; 2] {
        let w = self.axis().radius;
        let [lo, hi] = match self.lift {
            Lift::Overrun(f) => [-420., f.ceiling + 450.],
            Lift::Ridge(f, upper) => [
                f.elevation - 0.25 * f.height,
                f.elevation + upper.map_or(f.level, |b| b.level) + 2.0 * f.height,
            ],
            Lift::Inversion(f) => [-0.45 * f.depth, 2.1 * f.depth],
            Lift::Marine(f) => f.bounds(base),
        };
        [[-w, lo, -w], [w, hi, w]]
    }
}

#[cfg(test)]
mod tests {
    use super::grid::{Axis, Deck, SIDE};

    #[test]
    fn the_last_wet_column_spans_a_whole_slant_path() {
        for local in [6000., 11520., 28000., 48000.] {
            let axis = Axis {
                local,
                radius: 340_000.,
            };
            let pitch = axis.pitch();
            let join = 0.5 * local;
            let limit = local - 1.5 * pitch;
            assert!((axis.distance(join) - join).abs() < f64::EPSILON);
            assert!((axis.distance(join + 0.01) - join - 0.01).abs() < 1e-6);
            assert!((axis.distance(limit) - Deck::PATH_LIMIT).abs() < 1e-6);
            assert!((axis.distance(limit + pitch) - axis.radius).abs() < 1e-6);
            let mut previous = f64::NEG_INFINITY;
            for i in 0..=(SIDE - 1) * 32 {
                let v = (i as f64 / 32. + 0.5 - SIDE as f64 * 0.5) * pitch;
                let x = axis.distance(v);
                assert!(x > previous);
                assert!((axis.unbend(x) - v).abs() < 1e-6, "{v} at {local}");
                previous = x;
            }
        }
    }
}
