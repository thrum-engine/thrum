//! The heel and forefoot use the same trajectory for contact and drawing.
use super::{BODY, Map, WALK_ENDPOINTS, WALK_SECONDS};
use glam::DVec3;
use thrum_water::interaction::Mailbox;
use thrum_water_model::{Impulse, WATER_DENSITY};

const STEP: f64 = 0.34;
const STRIDE: f64 = 2.0 * STEP;
const TOE: f64 = 0.15;

#[derive(Clone, Copy, Default)]
pub(super) struct Foot {
    pub(super) heel: DVec3,
    pub(super) pitch: f64,
}

impl Foot {
    pub(super) fn at(map: &Map, seconds: f64, right: bool) -> Self {
        let age = (seconds - if right { STEP } else { 0. }).rem_euclid(STRIDE);
        let last = seconds - age;
        let swing = ((age - 0.30) / (STRIDE - 0.30)).max(0.0);
        let ease = swing * swing * (3. - 2. * swing);
        // Interpolate between the two stances, never differentiate
        // the height steps of the sampled paving during a swing.
        let stance = |time| {
            let place = centre(time);
            let x = place[0] - 0.058;
            let z = place[1] + if right { 0.086 } else { -0.086 };
            let floor = |offset| {
                map.hollow_bed_at([x + offset, z])
                    .expect("the whole stride lies in the yard")
            };
            let y = floor(0.0);
            let pitch = ((floor(TOE) - y) / TOE).atan();
            (DVec3::new(x, y, z), pitch)
        };
        let (from, start) = stance(last);
        let (to, end) = stance(last + STRIDE);
        let lift = (swing * std::f64::consts::PI).sin().powi(2);
        // Roll off the ball of the foot before bending the ankle for the
        // next landing. The toe stays above the local slope during toe-off.
        let roll = -0.24 * (swing * std::f64::consts::TAU).sin() * lift;
        Self {
            heel: from.lerp(to, ease) + DVec3::Y * (0.134 * lift),
            pitch: start + (end - start) * ease + roll,
        }
    }

    fn sole(self, offset: f64) -> DVec3 {
        let (s, c) = self.pitch.sin_cos();
        self.heel + DVec3::new(c, s, 0.) * offset
    }

    pub(super) fn cross(
        self,
        old: Self,
        map: &Map,
        mailbox: &Mailbox,
        tick: u64,
        id: u64,
        dt: f64,
    ) {
        for (i, offset, radius) in [(0, 0., 0.055), (1, TOE, 0.063)] {
            let at = self.sole(offset);
            let before = old.sole(offset);
            let place = [at.x, at.z];
            let Some(hit) = map.sample(place).filter(|h| h.body == BODY && h.depth > 0.) else {
                continue;
            };
            // Only the moving portion within the current water column
            // drives a wave. A rising pool under a planted foot does not.
            let (vertical, work) = sweep(before.y, at.y, hit.row.level, hit.depth, radius, dt);
            if vertical != 0. {
                mailbox.post_impact(
                    Impulse {
                        id: id + i,
                        place,
                        radius,
                        vertical,
                        tick,
                    },
                    work,
                );
            }
        }
    }
}

pub(super) fn centre(seconds: f64) -> [f64; 2] {
    std::array::from_fn(|axis| {
        let [from, to] = WALK_ENDPOINTS;
        from[axis] + (to[axis] - from[axis]) * seconds / WALK_SECONDS
    })
}

fn sweep(before: f64, after: f64, surface: f64, depth: f64, radius: f64, dt: f64) -> (f64, f64) {
    if dt <= 0.0 || depth <= 0.0 {
        return (0., 0.);
    }
    let wet = |y: f64| (surface - y).clamp(0., depth);
    let volume = (wet(after) - wet(before)).abs() * std::f64::consts::PI * radius * radius;
    // The full disk loads on entry. Only the water clinging to the tread
    // follows the rising sole in the opposite direction.
    let speed = (before - after) / dt;
    let mass = WATER_DENSITY * volume * if speed >= 0.0 { 1. } else { 0.12 };
    (mass * speed, 0.5 * mass * speed * speed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sole_sweeps_only_the_wet_part_and_stops_at_the_bed() {
        let push = |before, after| sweep(before, after, 0.04, 0.04, 0.055, 0.02);
        assert_eq!(push(0.06, 0.04), (0., 0.));
        assert_eq!(push(0.0, -0.02), (0., 0.));
        assert_eq!(push(0.01, 0.01), (0., 0.));
        let (j, w) = push(0.05, 0.03);
        assert!(
            (j - 0.01 * WATER_DENSITY * std::f64::consts::PI * 0.055_f64.powi(2)).abs() < 1e-10
        );
        assert!((w - 0.5 * j).abs() < 1e-10);
        assert!((push(0.03, 0.05).0 + 0.12 * j).abs() < 1e-10);
        assert!((push(0.04, 0.02).0 - j * 2.).abs() < 1e-10);
    }

    #[test]
    fn splitting_a_uniform_plunge_preserves_its_load_and_work() {
        let whole = sweep(0.06, -0.02, 0.04, 0.04, 0.06, 0.08);
        let mut sum = (0., 0.);
        for i in 0..8 {
            let y = 0.06 - 0.01 * f64::from(i);
            let part = sweep(y, y - 0.01, 0.04, 0.04, 0.06, 0.01);
            sum.0 += part.0;
            sum.1 += part.1;
        }
        assert!((whole.0 - sum.0).abs() < 1e-10);
        assert!((whole.1 - sum.1).abs() < 1e-10);
    }
}
