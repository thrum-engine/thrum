//! Swept volume of wet faces. Keep the two signs apart: a body
//! travelling parallel to the surface still makes a bow and a stern.
use super::{Vector, WaterLoad, along};

/// One sign of the volume swept through water in a step.
#[derive(Clone, Copy, Debug)]
pub struct SweptVolume {
    /// World x/z in metres at the centroid of the swept water.
    pub place: [f64; 2],
    /// Positive when a face pushes into water, negative for withdrawal. Cubic metres.
    pub volume: f64,
    /// Mean depth of the moving patch in metres.
    pub depth: f64,
    /// When during the step the volume was swept. Zero to one.
    pub fraction: f64,
}

#[derive(Default, Debug, Clone, Copy)]
pub(super) struct Flux {
    amount: f64,
    moment: Vector,
    time: f64,
}

impl Flux {
    pub(super) fn add(&mut self, place: Vector, depth: f64, rate: f64) {
        self.amount += rate;
        self.moment = along(self.moment, [place[0], depth, place[2]], rate);
    }

    pub(super) fn integrate(&mut self, flow: Self, centre: Vector, at: f64, dt: f64) {
        let local = along(flow.moment, [centre[0], 0., centre[2]], flow.amount);
        self.moment = along(self.moment, local, dt);
        self.time += flow.amount * dt * at;
        self.amount += flow.amount * dt;
    }

    pub(super) fn parts(
        pair: [Self; 2],
        seconds: f64,
        tick: f64,
    ) -> impl Iterator<Item = SweptVolume> {
        pair.into_iter()
            .filter(move |f| f.amount != 0. && seconds.is_finite() && seconds > 0.)
            .map(move |f| {
                let [x, depth, z] = f.moment.map(|m| m / f.amount);
                SweptVolume {
                    place: [x, z],
                    volume: f.amount * seconds,
                    depth,
                    fraction: if tick > 0. {
                        (f.time / (tick * f.amount)).clamp(0., 1.)
                    } else {
                        0.5
                    },
                }
            })
    }
}

impl WaterLoad {
    /// Water pushed out and drawn in by this velocity field held over
    /// the specified seconds. The centroids include angular motion.
    pub fn displacements(&self, seconds: f64) -> impl Iterator<Item = SweptVolume> {
        Flux::parts(self.flow, seconds, 0.)
    }
}
