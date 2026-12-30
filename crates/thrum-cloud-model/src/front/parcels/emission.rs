//! One cell at the sampled weather time, with its shared parcel destination.
use crate::front::{
    ascent::Ascent,
    cell::Cell,
    parcel::{Condensate, Parcel},
};

pub(super) struct Emission<'a> {
    pub(super) cell: &'a Cell,
    pub(super) out: &'a mut Vec<Parcel>,
    pub(super) age: f64,
    pub(super) fuel: f64,
    pub(super) convection: f64,
    pub(super) shear: [f64; 2],
    pub(super) cap_wind: [f64; 2],
}

impl Emission<'_> {
    pub(super) fn add(
        &mut self,
        phase: Condensate,
        centre: [f64; 3],
        radii: [f64; 3],
        floor: f64,
        concentration: f64,
    ) {
        if concentration > 0.0 {
            self.out.push(Parcel {
                centre,
                radii,
                floor,
                concentration,
                phase,
                spread: None,
                incline: [0.0; 2],
                descent: if phase == Condensate::Rain {
                    self.cell.descent
                } else {
                    [0.0; 3]
                },
            });
        }
    }

    /// Air lifted at different times arrives at different positions.
    /// The steering integral comes from the same ascent as the height.
    pub(super) fn drift(&self, path: &Ascent, height: f64) -> [f64; 2] {
        let [dt, steering] = path.drift_at(height);
        [
            self.shear[0] * steering,
            self.shear[1] * steering - self.cell.inflow() * dt,
        ]
    }
}
