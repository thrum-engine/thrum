//! A continuous stream arriving at a pool. Follow its instantaneous
//! contact line. The sheet and spray sample the coverage of the impact,
//! whose volume, impulse and surface tracer belong to the receiver.
use super::section::{Ring, Section, connect};
use crate::liquid::{drop::Droplet, vertex::Vertex};
use glam::Vec3;
use std::f32::consts::TAU;
use thrum_water_model::CAPILLARY_COEFFICIENT;
use thrum_water_model::JET_SIDES as N;

#[expect(
    clippy::cast_possible_truncation,
    reason = "scene coordinates use single precision"
)]
const G: f32 = thrum_water_model::GRAVITY as f32;
const BEADS: usize = 144;

/// The footprint of a landed [super::FreeJet]. Keep this for the
/// current presentation only. The pool simulation owns the transfer.
#[derive(Clone, Copy, Debug)]
pub struct JetImpact {
    centre: Vec3,
    edge: Ring,
    drift: Vec3,
    height: f32,
    flow: f32,
}

impl JetImpact {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "local flight in display precision"
    )]
    pub(super) fn from_section(section: &Section, level: f32) -> Option<Self> {
        let v = section.velocity;
        let down = -v.y;
        if down <= 0. {
            return None;
        }
        let centre = section.centre.with_y(level);
        let edge = section.points.map(|p| {
            // Each part of the footprint crosses the level at a different
            // age. A lower edge already in the water starts at the mouth.
            let h = p.y - level;
            let arrival = (down * down + 2. * G * h).max(0.).sqrt();
            let dt = (2. * h / (down + arrival)).max(-(section.release.age as f32));
            (p + dt * v).with_y(level)
        });
        // Hydrostatic reaction over a width w and depth H scales as
        // rho g w H². Balance the downward momentum flux, bounded by
        // the incident head. In a long slot use the whole contact line.
        let flow =
            section.release.area_m2 as f32 * Vec3::from_array(section.release.velocity).length();
        let width = (edge[0] - edge[N / 2])
            .length()
            .max((flow * down / G).cbrt());
        let height = (flow * down / (G * width))
            .sqrt()
            .min(0.5 * down * down / G);
        if height <= 0. || !height.is_finite() {
            return None;
        }
        Some(Self {
            centre,
            edge,
            drift: v.with_y(0.),
            height,
            flow,
        })
    }

    /// Maximum additional triangles per call to [Self::splash].
    pub const TRIANGLES: usize = 6 * N + 8 * BEADS;

    /// Draw the rim and ballistic ejecta for a continuous inflow.
    /// The local pool depth in metres dissipates the impact. Both the
    /// time since first arrival and the interval since the last view are
    /// seconds. Reject ejecta that would cross the caller's solid boundaries.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "local lengths and bounded angular samples"
    )]
    pub fn splash(
        &self,
        out: &mut Vec<Vertex>,
        depth: f32,
        time: f32,
        elapsed: f32,
        mut free: impl FnMut(Droplet) -> bool,
    ) {
        let cushion = self.height / (self.height + depth.max(0.));
        let height = self.height * (0.25 + 0.75 * cushion);
        let progress = (time.max(0.) * (G / height).sqrt()).min(1.);
        // Detachment requires enough energy to make the new surface.
        let we = G * height * height / CAPILLARY_COEFFICIENT as f32;
        let broken = (1. - 6. / we).max(0.);
        if broken == 0. {
            return;
        }
        let lift = (G * height * broken).sqrt();
        let drift = self.drift * (0.22 * cushion);
        let direction: Ring = std::array::from_fn(|i| {
            let from = self.edge[(i + N - 1) % N];
            let to = self.edge[(i + 1) % N];
            let radial = (self.edge[i] - self.centre).normalize_or_zero();
            let outward = (to - from).cross(Vec3::Y).normalize_or(radial);
            (radial + outward * outward.dot(radial)).normalize_or(radial)
        });
        let ring = |r: f32| -> [Vertex; N] {
            std::array::from_fn(|i| {
                let angle = TAU * i as f32 / N as f32;
                let pulse = (0.5 + 0.5 * (angle * 7. - time * 16.).sin())
                    * (0.5 + 0.5 * (angle * 11. + time * 9.).sin());
                let radial = direction[i];
                let speed = lift * (0.34 + 0.57 * pulse);
                let travel = (r - 0.42) * 0.55 * lift / G;
                let step = drift + radial * (lift * 0.52);
                let start = self.edge[i] + step * travel;
                let p = start
                    + Vec3::Y
                        * ((0.09 + 0.48 * pulse) * r * r * progress - 0.10 * (1. - r))
                        * height;
                let n = (Vec3::Y * (1. - r) - radial * r).normalize();
                let motion = step + Vec3::Y * speed;
                Vertex {
                    position: p.to_array(),
                    normal: n.to_array(),
                    displacement: (motion * elapsed).to_array(),
                    aeration: broken * (0.55 + 0.36 * pulse),
                    thickness: height * (0.18 - 0.14 * r),
                    curved: 0.65,
                    material: [p.x, p.z],
                    turbulence: [0.; 2],
                }
            })
        };
        let mut last = ring(0.);
        for r in [0.45, 0.78, 1.] {
            let next = ring(r);
            connect(out, &last, &next);
            last = next;
        }
        // Keep release phases independent of changes in the head.
        // Over one period the proxies carry at most two percent of
        // the throughflow, even at full breakup on a shallow floor.
        let period = (2. * lift / G).max(0.48);
        let volume = 0.02 * broken * self.flow * period / BEADS as f32;
        let size = (1.5 * volume / TAU).cbrt().min(0.15 * height);
        for i in 0..BEADS {
            let sector = i % N;
            let phase = i as f32 * 2.399_963;
            let age = (time / period + phase * 2.71).fract() * period;
            let u = lift * (0.32 + 0.68 * (phase * 7.31).cos().abs());
            if age > time || G * age >= 2. * u {
                continue;
            }
            let sideways = lift * (0.45 + 0.45 * (phase * 1.76).sin());
            let launch = drift + direction[sector] * sideways + u * Vec3::Y;
            let position = self.edge[sector] + age * (launch - Vec3::Y * (0.5 * G * age));
            let radius = size * (0.37 + 0.63 * (phase * 3.13).sin().abs());
            let drop = Droplet {
                centre: position.to_array(),
                velocity: (launch - age * G * Vec3::Y).to_array(),
                radius,
                aeration: 0.04 + 0.32 * G * age / (2. * u),
            };
            if free(drop) {
                drop.spray(out, elapsed.min(age));
            }
        }
    }
}
