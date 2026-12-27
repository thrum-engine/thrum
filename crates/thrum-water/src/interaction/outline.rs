//! A brief strike of a shell integrated by the host. Keep its pressure
//! centre for waves, but let the ejecta start at the actual wet boundary.
use super::{Collision, Kick, Mailbox, SprayPath};
use thrum_water_model::{Impulse, WaterLoad};

type Point = [f64; 2];

impl Mailbox {
    /// Post the first downward strike from a [`thrum_water_model::WaterHull`].
    /// Give the step in seconds, hull radius in metres, load and segments
    /// from `load_with_waterline` at its start. Half the lost work feeds
    /// the splash. An empty or degenerate section gives a radial splash.
    /// Use [`Self::post_displacement`] for continuing contact.
    ///
    /// # Panics
    /// Panics if another thread poisoned the mailbox.
    pub fn post_hull_entry(
        &self,
        id: u64,
        tick: u64,
        dt: f64,
        radius: f64,
        load: &WaterLoad,
        waterline: &[[[f64; 2]; 2]],
    ) {
        let Some([x, _, z]) = load.pressure_centre() else {
            return;
        };
        let [fx, fy, fz] = load.dynamic;
        if !dt.is_finite() || dt <= 0. || fy <= 0. {
            return;
        }
        let impulse = Impulse {
            id,
            tick,
            place: [x, z],
            radius,
            vertical: fy * dt,
        };
        let mut kick = Kick::impact(impulse, 0.5 * load.dissipation * dt);
        kick.remaining = Some(1.);
        kick.spray_path = outline(waterline);
        self.collide(kick, Collision::Oblique([-fx * dt, -fz * dt]));
    }
}

// Bound a compact section by four pairs of planes. Align the first
// with its longest edge, then trim the corners at the furthest contact
// in normalized coordinates. The result fits the same four floats as a
// travelling strike. It deliberately spans holes and concavities.
#[expect(
    clippy::cast_possible_truncation,
    reason = "local GPU distances in metres"
)]
fn outline(lines: &[[Point; 2]]) -> Option<SprayPath> {
    let edge = |&[[x, z], [u, v]]: &[Point; 2]| [u - x, v - z];
    let length = |[x, z]: Point| x.hypot(z);
    let [u, v] = lines
        .iter()
        .map(edge)
        .max_by(|&a, &b| length(a).total_cmp(&length(b)))?;
    let span = u.hypot(v);
    if !span.is_normal() {
        return None;
    }
    let (a, b) = (u / span, v / span);
    let [x, z] = lines[0][0];
    let local = |&[p, q]: &Point| [a * (p - x) + b * (q - z), a * (q - z) - b * (p - x)];
    let mut lo = [0_f64; 2];
    let mut hi = [0_f64; 2];
    for point in lines.iter().flatten().map(local) {
        for i in 0..2 {
            if !point[i].is_finite() {
                return None;
            }
            lo[i] = lo[i].min(point[i]);
            hi[i] = hi[i].max(point[i]);
        }
    }
    let (l, w) = (0.5 * (hi[0] - lo[0]), 0.5 * (hi[1] - lo[1]));
    if l.min(w) < 1e-6 || !(l as f32).is_finite() || !(w as f32).is_finite() {
        return None;
    }
    let (p, q) = (lo[0].midpoint(hi[0]), lo[1].midpoint(hi[1]));
    let corner = lines
        .iter()
        .flatten()
        .map(local)
        .map(|[s, t]| (s - p).abs() / l + (t - q).abs() / w)
        .fold(1_f64, f64::max);
    Some(SprayPath {
        place: [x + a * p - b * q, z + b * p + a * q],
        remaining: Some(1.),
        travel: [(a * l) as f32, (b * l) as f32, -(w as f32), corner as f32],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interaction::Limits;
    use thrum_water_model::{BodyMotion, Surface};

    #[test]
    fn a_rotated_section_sets_the_splash_but_keeps_the_impulse_at_the_pressure_centre() {
        let water = Surface {
            wet: true,
            ..Surface::default()
        };
        let mut load = WaterLoad::default();
        let body = BodyMotion {
            velocity: [0., -2., 0.],
            ..BodyMotion::default()
        };
        load.add_face(
            body,
            [[5., -0.1, 2.], [5.3, -0.1, 2.], [5., -0.1, 2.2]],
            [5., 2.],
            &water,
        );
        let dt = 1. / 60.;
        let sender = Mailbox::new(Limits::default(), false, None);
        for (tick, angle) in (1..).zip([-1.9_f64, -0.41, 0., 0.28, 1.3]) {
            let (s, c) = angle.sin_cos();
            let [a, b, d, e] = [[-0.3, -0.2], [0.3, -0.2], [0.3, 0.2], [-0.3, 0.2]]
                .map(|[x, z]| [5. + x * c - z * s, 2. + x * s + z * c]);
            let cut = [[a, b], [b, d], [d, e], [e, a]];
            sender.post_hull_entry(1, tick, dt, 0.25, &load, &cut);
            sender.post_hull_entry(2, tick, dt, 0.25, &load, &[]);
            let pages = sender.pages.lock().unwrap();
            let hits = &pages.impulses[&tick].impulses;
            assert_eq!(hits.len(), 2);
            let section = hits[0].spray_path();
            let [x, z, width, corner] = section.travel.map(f64::from);
            assert!((x * s - z * c).abs() < 1e-7);
            assert!((x.hypot(z) - 0.3).abs() < 1e-7);
            assert!((width + 0.2).abs() < 1e-7 && (corner - 2.).abs() < 1e-7);
            assert!((section.place[0] - 5.).abs() < 1e-10 && (section.place[1] - 2.).abs() < 1e-10);
            assert_eq!(hits[1].spray_path().travel, [0.; 4]);
            for hit in hits {
                let [px, _, pz] = load.pressure_centre().unwrap();
                assert_eq!(hit.impulse.place, [px, pz]);
                assert_eq!(hit.impulse.vertical, load.dynamic[1] * dt);
                assert_eq!(hit.work_j, 0.5 * load.dissipation * dt);
                assert_eq!(hit.remaining, Some(1.));
                assert_eq!(hit.spray_path().remaining, hit.remaining);
            }
        }
        assert!(outline(&[[[0., 0.], [1., 1.]]]).is_none());
        assert!(outline(&[[[1., 0.], [1., 0.]]]).is_none());
    }
}
