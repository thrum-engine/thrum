//! A narrow-band approximation to free heave for a floating shell.
//! Resolve the resting waterplane once. At the frequency of that mode
//! replace radiation history by an added mass and a damping coefficient.
use crate::immersion::{
    BodyMotion, WaterLoad,
    vector::{Vector, cross, dot},
};
use crate::{GRAVITY, Surface, WATER_DENSITY as RHO};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Heave {
    pub(super) area: f64,
    added: f64,
    damping: f64,
}

impl Heave {
    pub(super) fn for_shell(faces: &[[Vector; 3]], mass: f64, mut low: f64, mut high: f64) -> Self {
        let volume: f64 = faces
            .iter()
            .map(|&[a, b, c]| dot(a, cross(b, c)) / 6.)
            .sum();
        if mass >= volume * RHO {
            return Self::default();
        }
        let keel = low;
        let mut water = Surface {
            wet: true,
            ..Surface::default()
        };
        let mut load = WaterLoad::default();
        for _ in 0..28 {
            let at = low.midpoint(high);
            water.sample.height = at;
            load = WaterLoad::default();
            for &face in faces {
                load.add_face(BodyMotion::default(), face, [0.; 2], &water);
            }
            if load.force[1] < mass * GRAVITY {
                low = at;
            } else {
                high = at;
            }
        }
        let area = load.waterplane;
        if area <= 0. {
            return Self::default();
        }
        let r = (area / PI).sqrt();
        // One side of a normal disk entrains 4 rho r³/3. Weight the
        // projected underside by its vertical normal for sloping faces.
        let added = 4. / 3. * RHO * r.powi(3) * (load.vertical_area / area).min(1.);
        let omega = (RHO * GRAVITY * area / (mass + added)).sqrt();
        let k = omega.powi(2) / GRAVITY;
        // Deep-water radiation of a small oscillating volume source.
        // Flux = area * heave velocity. Attenuate its power at the
        // keel and by a Gaussian of the same variance as a disk.
        let draft = water.sample.height - keel;
        let damping =
            0.5 * RHO * omega * k * area.powi(2) * (-2. * k * draft - (k * r * 0.5).powi(2)).exp();
        Self {
            area,
            added,
            damping,
        }
    }

    pub(super) fn react(self, load: &mut WaterLoad, mass: f64, rise: f64) {
        if self.area <= 0. {
            return;
        }
        let active = (load.waterplane / self.area).clamp(0., 1.);
        let radiation = active * self.damping * rise;
        let net = load.force[1] - mass * GRAVITY - radiation;
        let acceleration = net / (mass + active * self.added);
        load.force[1] = (GRAVITY + acceleration) * mass;
        load.dynamic[1] -= radiation;
        load.dissipation += radiation * rise;
    }
}
