//! Fixed-step pressure response at the launch's buoyancy stations.
//! Only the force law reads this projection. The interaction solver owns
//! the rendered and queried wake. Both take the same waterplane endpoints.
use super::super::{plane, reference};
use super::Body;
use glam::DVec2;
use std::f64::consts::TAU;
use thrum_water::interaction::Waterplane;

// Approximate the radiated modes by still deep water. Retain the hull-scale
// part of the near window (64 m, wavelengths down to 3.2 m per axis).
const ORDER: i32 = 20;
const BINS: usize = ORDER as usize;
const SPAN: f64 = 64.;
const STEP: f64 = TAU / SPAN;
const GRAVITY: f64 = 9.81;

// Separate the phase along each axis once per station. All modes then
// use the product instead of taking a sine and cosine per station.
struct Phase {
    x: [DVec2; BINS + 1],
    z: [DVec2; 2 * BINS + 1],
}

impl Phase {
    fn new([x, z]: [f64; 2]) -> Self {
        let mut a = DVec2::X;
        let mut b = DVec2::from_angle(f64::from(ORDER) * STEP * z);
        let dx = DVec2::from_angle(-STEP * x);
        let dz = DVec2::from_angle(-STEP * z);
        Self {
            x: std::array::from_fn(|_| {
                let v = a;
                a = a.rotate(dx);
                v
            }),
            z: std::array::from_fn(|_| {
                let v = b;
                b = b.rotate(dz);
                v
            }),
        }
    }

    fn at(&self, i: usize, j: usize) -> DVec2 {
        self.x[i].rotate(self.z[j])
    }
}

struct Projection {
    plane: Waterplane,
    excess: f64,
    axis: DVec2,
    origin: Phase,
    stations: [Phase; 6],
}

impl Projection {
    fn new(body: &Body) -> Self {
        let plane = plane(body);
        Self {
            plane,
            excess: plane.force - reference(body),
            axis: DVec2::from_angle(plane.heading),
            origin: Phase::new(plane.place),
            stations: std::array::from_fn(|j| {
                let p = body.station(j);
                Phase::new([p.x, p.z])
            }),
        }
    }

    fn patch(&self, k: DVec2, i: usize, j: usize) -> DVec2 {
        let x = self.axis.dot(k);
        let z = self.axis.perp_dot(k);
        let load = self.plane;
        let edge = sinc(0.5 * x * load.spread) * sinc(0.5 * z * load.spread);
        let area = sinc(x * load.half_extent[0]) * sinc(z * load.half_extent[1]);
        // Pair conjugates. Omit DC so a load cannot change the lake level.
        self.origin.at(i, j)
            * (2. / (f64::from(thrum_water::interaction::DENSITY) * GRAVITY * SPAN * SPAN)
                * area
                * edge
                * edge)
    }
}

#[derive(Default)]
struct Mode {
    height: DVec2,
    rate: DVec2,
    last: DVec2,
    offset: DVec2,
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-6 { 1. } else { x.sin() / x }
}

impl Mode {
    fn advance(&mut self, pressure: DVec2, offset: DVec2, omega: f64, dt: f64, decay: f64) {
        // Match the GPU endpoint conversion. Evolve the actual force
        // through the tick. Exclude only the reference displacement
        // from the height seen by the stations.
        let angle = omega * dt;
        let (s, c) = angle.sin_cos();
        let impulse = pressure - self.last;
        let h = self.height + self.offset;
        self.height = decay * (c * h + s / omega * self.rate + (s / angle) * impulse - offset);
        self.offset = offset;
        self.rate = decay * (-omega * s * h + c * self.rate + ((c - 1.) / dt) * impulse);
        self.last = pressure;
    }
}

pub(super) struct Response {
    modes: Vec<Mode>,
    weights: Vec<f64>,
}

impl Response {
    pub(super) fn new() -> Self {
        // Fourier transform of the seven-point station disk in
        // query/wake.wgsl, shared by both launches for the entire ride.
        let cell = f64::from(thrum_water::interaction::Witness::CELL_METRES[0]);
        let r = super::super::super::CRAFT.station_radius;
        let ring = (2. * (r * r - cell * cell) / 3.).sqrt();
        let mut weights = Vec::new();
        for x in 0..=ORDER {
            for z in (if x == 0 { 1 } else { -ORDER })..=ORDER {
                let a = ring * f64::from(x) * STEP;
                let b = ring * f64::from(z) * STEP * 0.5 * 3_f64.sqrt();
                weights.push(0.25 * (1. + a.cos() + 2. * (0.5 * a).cos() * b.cos()));
            }
        }
        Self {
            weights,
            modes: (0..(2 * BINS * (BINS + 1)))
                .map(|_| Mode::default())
                .collect(),
        }
    }

    pub(super) fn advance(&mut self, bodies: &[Body], dt: f64, reset: bool) -> [[f64; 6]; 2] {
        let mut result = [[0.; 6]; 2];
        let hulls = [
            Some(Projection::new(&bodies[0])),
            bodies.get(1).map(Projection::new),
        ];
        let mut modes = self.modes.iter_mut().zip(&self.weights);
        let decay = 0.997_f64.powf(dt * 60.);
        for (i, x) in (0..=BINS).zip(0_u32..) {
            let start = if i == 0 { BINS + 1 } else { 0 };
            for (j, z) in (0..=2 * BINS).zip(-ORDER..).skip(start) {
                let (mode, &weight) = modes.next().expect("conjugate pairs");
                let k = DVec2::new(f64::from(x), f64::from(z)) * STEP;
                let mut pressure = DVec2::ZERO;
                let mut offset = DVec2::ZERO;
                for hull in hulls.iter().flatten() {
                    let patch = hull.patch(k, i, j);
                    pressure += patch * hull.plane.force;
                    offset += patch * hull.excess;
                }
                if reset {
                    *mode = Mode {
                        last: pressure,
                        offset,
                        ..Default::default()
                    };
                    continue;
                }
                mode.advance(pressure, offset, (GRAVITY * k.length()).sqrt(), dt, decay);
                for (out, hull) in result.iter_mut().zip(hulls.iter().flatten()) {
                    for (height, point) in out.iter_mut().zip(&hull.stations) {
                        *height += weight * mode.height.dot(point.at(i, j));
                    }
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::floating::Hull;

    #[test]
    fn resting_displacement_is_excluded_and_a_reseek_clears_radiation() {
        let mut response = Response::new();
        let mut bodies = [Body::new(0, Hull::Craft, [0.; 2], 0., 0.)];
        let dt = 1. / 60.;
        let first = response.advance(&bodies, 0., true);
        assert_eq!(first, [[0.; 6]; 2]);
        assert_eq!(first, response.advance(&bodies, dt, false));
        let load = plane(&bodies[0]);
        assert_eq!(load.id, bodies[0].id);
        assert!((load.force - 3600. * 9.806_65).abs() < 1e-8);
        bodies[0].position.x += 0.1;
        let wake = response.advance(&bodies, dt, false);
        assert!(wake[0][0] < 0. && wake[0][4] > 0.);
        assert_eq!(first, response.advance(&bodies, dt, true));
        assert_eq!(first, response.advance(&bodies, dt, false));
        bodies[0].position.x = 0.;
        response.advance(&bodies, dt, true);
        bodies[0].position.x += 0.1;
        assert_eq!(wake, response.advance(&bodies, dt, false));
    }

    #[test]
    fn motion_drives_trim_and_reaches_the_other_hull_in_either_order() {
        let mut bodies = [
            Body::new(0, Hull::Craft, [0.; 2], 0., 0.),
            Body::new(1, Hull::Craft, [-8., 0.], 0., 0.),
        ];
        let mut response = Response::new();
        let mut reversed = Response::new();
        let mut alone = Response::new();
        let mut encounter = 0_f64;
        for tick in 0..=180 {
            bodies[0].position.x = f64::from(tick) * 4.7 / 60.;
            bodies[1].position.x = bodies[0].position.x - 8.;
            let a = response.advance(&bodies, 1. / 60., tick == 0);
            let b = reversed.advance(&[bodies[1], bodies[0]], 1. / 60., tick == 0);
            assert_eq!(a, [b[1], b[0]]);
            if tick == 180 {
                assert!(a[0][0] < -0.15 && a[0][4] > 0.08);
                assert!((a[0][0] - a[0][1]).abs() < 1e-8);
            }
            let single = alone.advance(&bodies[1..], 1. / 60., tick == 0);
            encounter = encounter.max((a[1][4] - single[0][4]).abs());
        }
        assert!(encounter > 0.01);
    }
}
