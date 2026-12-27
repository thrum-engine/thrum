//! Hydrostatic law shared by the launch's stations.
use super::{Hull, shell};
use std::sync::LazyLock;
use thrum_water_model::DisplacementCurve;

pub(in crate::floating) struct Loading {
    curve: DisplacementCurve,
    volume: f64,
    pub(in crate::floating) level: f64,
    pub(in crate::floating) head: f64,
    pub(in crate::floating) buoyancy_height: f64,
    pub(in crate::floating) midpoint: f64,
    pub(in crate::floating) half_extent: [f64; 2],
    pub(in crate::floating) station_radius: f64,
}

pub(in crate::floating) static CRAFT: LazyLock<Loading> = LazyLock::new(|| {
    let curve = DisplacementCurve::new(&shell::geometry(super::KEEL)).expect("closed launch shell");
    let volume = Hull::Craft.mass() / f64::from(thrum_water::interaction::DENSITY);
    let (level, area) = curve.waterline(volume).expect("floating load");
    // Integrating volume over height gives the first moment of depth.
    let buoyancy_height = level - curve.at(level).integral / volume;
    let (midpoint, length) = super::wetted::span(level);
    let head = volume / area;
    // Each station supports a sixth of the waterplane. A disk of
    // radius r contributes variance r²/4 on each axis. Add the same
    // depth spread as in the outgoing pressure, in quadrature.
    let radius = (area * super::super::STATION_WEIGHT / std::f64::consts::PI).sqrt();
    Loading {
        midpoint,
        half_extent: [0.5 * length, 0.5 * area / length],
        station_radius: radius.hypot(2. * head),
        curve,
        volume,
        level,
        head,
        buoyancy_height,
    }
});

// Longitudinal resistance at the design waterline. The face pressures
// vary smoothly between deep flow and a free edge, so tabulate their
// force coefficient once in both directions. The engine clips the shell.
const SPEEDS: [f64; 9] = [0.01, 0.1, 0.5, 1., 2., 3., 5., 8., 15.];
static DRAG: LazyLock<[[f64; SPEEDS.len()]; 2]> = LazyLock::new(|| {
    use thrum_water_model::{BodyMotion, Surface, WATER_DENSITY, WaterLoad};
    let faces = shell::geometry(super::KEEL);
    let mut surface = Surface {
        wet: true,
        ..Surface::default()
    };
    surface.sample.height = CRAFT.level;
    let rho = f64::from(thrum_water::interaction::DENSITY);
    let length = 2. * CRAFT.half_extent[0];
    [1., -1.].map(|sign| {
        SPEEDS.map(|speed| {
            let mut load = WaterLoad::default();
            let body = BodyMotion {
                velocity: [sign * speed, 0., 0.],
                ..BodyMotion::default()
            };
            for &face in &faces {
                load.add_face(body, face, [0.; 2], &surface);
            }
            // Approximate smooth hull in temperate water. Blasius at
            // low speed and the ITTC-1957 correlation at cruising speed.
            let re = speed * length / 1.0e-6;
            let skin = if re < 500_000. {
                1.328 / re.sqrt()
            } else {
                0.075 / (re.log10() - 2.).powi(2)
            };
            let form = -sign * load.dynamic[0] / (speed * speed * WATER_DENSITY);
            rho * (form + 0.5 * skin * load.wet_area) / Hull::Craft.mass()
        })
    })
});

pub(in crate::floating) fn resistance(velocity: f64) -> f64 {
    let curve = &DRAG[usize::from(velocity < 0.)];
    let u = velocity.abs();
    let i = SPEEDS
        .partition_point(|s| *s < u)
        .clamp(1, SPEEDS.len() - 1);
    let w = ((u - SPEEDS[i - 1]) / (SPEEDS[i] - SPEEDS[i - 1])).clamp(0., 1.);
    u * (curve[i - 1] + w * (curve[i] - curve[i - 1]))
}

impl Loading {
    pub(in crate::floating) fn lift(&self, immersion: f64) -> f64 {
        self.curve.at(immersion).volume / self.volume
    }

    pub(in crate::floating) fn work(&self, immersion: f64) -> f64 {
        self.curve.at(immersion).integral / self.volume
    }
}
