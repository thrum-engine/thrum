//! A turbulent round jet in free fall. Material labels are times at
//! the nozzle. Tick and view sample the same trajectory independently.
use super::{GRAVITY, TAP, TAP_RADIUS, TAP_SPEED};
use thrum_water_model::JetInlet;

pub(in crate::floating) struct Tap(JetInlet);

impl Tap {
    pub(super) fn new() -> Self {
        Self(
            JetInlet::new(
                std::f64::consts::PI * TAP_RADIUS * TAP_RADIUS,
                TAP_SPEED,
                None,
            )
            .expect("round tap"),
        )
    }

    pub(in crate::floating) fn label(&self, birth: f64) -> f64 {
        birth * self.0.label_rate()
    }

    // Air fraction of the swept cross-section of an intact corrugated
    // vertical jet. A two-sigma annulus estimates the cavity width. Use
    // this share to limit the work available to sustain the surface film.
    pub(super) fn air_share(&self, age: f64, radius: f64) -> f64 {
        1. - (radius / (radius + 2. * self.0.spread(age))).powi(2)
    }

    pub(in crate::floating) fn trajectory(&self, birth: f64, age: f64) -> [f64; 3] {
        let [x, z] = self.0.offset(self.label(birth), age);
        [
            TAP[0] + x,
            TAP[1] - age * (TAP_SPEED + 0.5 * GRAVITY * age),
            TAP[2] + z,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_water_model::JET_SIDES as SIDES;

    #[test]
    fn falling_sections_carry_the_emitted_flow_at_the_projected_centre() {
        let tap = Tap::new();
        for i in 0..161 {
            let birth = f64::from(i) / 60.;
            let age = f64::from(i) / 1100.;
            let centre = tap.trajectory(birth, age);
            let section = tap
                .0
                .section(tap.label(birth), age, TAP_SPEED + GRAVITY * age)
                .map(|[x, z]| [centre[0] + x, centre[1], centre[2] + z]);
            let mut area = 0.;
            let mut x = 0.;
            let mut z = 0.;
            for j in 0..SIDES {
                let a = section[j];
                let b = section[(j + 1) % SIDES];
                let w = 0.5
                    * ((a[0] - centre[0]) * (b[2] - centre[2])
                        - (b[0] - centre[0]) * (a[2] - centre[2]));
                assert!(w > 0.);
                x += w * (a[0] + b[0] + centre[0]) / 3.;
                z += w * (a[2] + b[2] + centre[2]) / 3.;
                area += w;
            }
            assert!((area * (TAP_SPEED + GRAVITY * age) - super::super::FILL_RATE).abs() < 2e-15);
            assert!((x / area - centre[0]).hypot(z / area - centre[2]) < 1e-14);
        }
    }
}
