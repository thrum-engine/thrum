use super::*;
use crate::immersion::dot;

pub(super) fn shell([a, b, c]: Vector, tilt: f64) -> Vec<[Vector; 3]> {
    let mut faces = Vec::new();
    let (s, k) = tilt.sin_cos();
    for axis in 0..3 {
        for sign in [-1., 1.] {
            let [p, q, r, t] = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[u, v]| {
                let mut x = [0.; 3];
                x[axis] = sign;
                x[(axis + 1) % 3] = sign * u;
                x[(axis + 2) % 3] = v;
                [
                    a * x[0] * k - b * x[1] * s,
                    a * x[0] * s + b * x[1] * k,
                    c * x[2],
                ]
            });
            faces.extend([[p, q, r], [r, t, p]]);
        }
    }
    faces
}

fn pool() -> Surface {
    Surface {
        wet: true,
        ..Surface::default()
    }
}

#[test]
fn the_waterline_follows_a_rolled_box_cut_by_an_inclined_surface() {
    let hull = WaterHull::new(shell([0.2, 0.3, 0.12], 0.), 12.).unwrap();
    let mut surface = pool();
    let body = BodyMotion {
        centre: [4.23e5, 0., -210.],
        velocity: [0.7, -2., 0.],
        angular: [0., 1.4, -0.25],
    };
    let [x, _, z] = body.centre;
    for angle in [-0.38_f64, 0., 0.21] {
        let (s, c) = angle.sin_cos();
        let axes = [[c, s, 0.], [-s, c, 0.], [0., 0., 1.]];
        for slope in [-0.19, 0., 0.18] {
            surface.sample.slope[0] = slope;
            // Substitute y = slope * dx into the equation of the wall.
            let half = 0.2 / (c + s * slope);
            let mut perimeter = 0.;
            let traced = hull.load_with_waterline(body, axes, [x, z], &surface, |[a, b]| {
                for [u, v] in [a, b] {
                    let edge = ((u - x).abs() / half).max((v - z).abs() / 0.12);
                    assert!((edge - 1.).abs() < 1e-8);
                }
                perimeter += (b[0] - a[0]).hypot(b[1] - a[1]);
            });
            assert!((perimeter - 4. * (half + 0.12)).abs() < 1e-8);
            let plain = hull.load(body, axes, [x, z], &surface);
            assert_eq!(traced.force, plain.force);
            assert_eq!(traced.torque, plain.torque);
        }
        for height in [-2., 2., 0.] {
            let mut water = pool();
            water.wet = height != 0.;
            water.sample.height = height;
            let _ = hull.load_with_waterline(body, axes, [x, z], &water, |_| panic!("no crossing"));
        }
    }
}

// Dimensions and mass from SPHERIC Test 12 (free floating box),
// https://www.spheric-sph.org/tests/test-12 . This checks the analytic
// hydrostatic limit, not the measured response to the flap wavemaker.
#[test]
fn a_free_hull_has_the_expected_draft_and_righting_moment() {
    let width: f64 = 0.1;
    let length = 0.29;
    let height = 0.05;
    let mass = 0.986;
    let faces = shell([width / 2., height / 2., length / 2.], 0.);
    let hull = WaterHull::new(faces, mass).unwrap();
    let draft = mass / (crate::WATER_DENSITY * width * length);
    let gm = width.powi(2) / (12. * draft) - (height - draft) / 2.;
    assert!((draft - 0.034).abs() < 1e-12);
    let water = Surface {
        wet: true,
        ..Surface::default()
    };
    let motion = BodyMotion {
        centre: [45.1, height / 2. - draft, 32.4],
        ..BodyMotion::default()
    };
    for angle in [-0.0001_f64, 0., 0.0001] {
        let (s, c) = angle.sin_cos();
        let load = hull.load(
            motion,
            [[c, s, 0.], [-s, c, 0.], [0., 0., 1.]],
            [45.1, 32.4],
            &water,
        );
        assert!((load.force[1] - mass * GRAVITY).abs() < 1e-7);
        let predicted = -mass * GRAVITY * gm * angle;
        assert!(
            (load.torque[2] - predicted).abs() < 1e-10,
            "{:?} vs {predicted}",
            load.torque
        );
        assert!(load.displacements(1. / 60.).next().is_none());
    }
}

#[test]
fn the_same_shell_admits_air_according_to_wetting_motion_and_clearance() {
    let faces = shell([0.03; 3], 0.);
    let enter = |speed: f64, across, depth| {
        let water = Surface { depth, ..pool() };
        WaterEntry::from_touch(&faces, [4.3, 8.], [across, -speed, 0.], 1.7, &water).unwrap()
    };
    let wet = 15_f64.to_radians();
    let dry = 110_f64.to_radians();
    let drop = enter(5., 0., 1.);
    near(drop.radius(), 0.06 / PI.sqrt());
    assert_eq!(drop.cavity_radius(wet), 0.);
    near(drop.cavity_radius(dry), drop.radius());
    near(enter(10., 0., 1.).cavity_radius(wet), drop.radius());
    assert_eq!(enter(5., 0., 0.025).cavity_radius(dry), 0.);
    assert_eq!(enter(5., 8., 1.).cavity_radius(dry), 0.);
    assert_eq!(enter(0.1, 0., 1.).cavity_radius(dry), 0.);
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 2.0e-8 * b.abs().max(1.), "{a} {b}");
}

#[test]
fn a_plank_both_planes_and_plunges_with_the_same_input_momentum() {
    let mut results = Vec::new();
    for tilt in [0.30, -0.30] {
        let body = shell([0.1, 0.008, 0.07], tilt);
        let mass = 0.93;
        let v = [8., -2., 0.];
        let contact = WaterEntry::from_touch(&body, [30., -17.], v, mass, &pool()).unwrap();
        let finish = contact.last();
        let mut momentum = v.map(|x| x * mass);
        let mut loss = 0.;
        let mut prior = 0.;
        for load in contact.loads() {
            assert!(load.time > prior && load.time < finish.time);
            assert!(load.loss >= 0.);
            prior = load.time;
            momentum = along(momentum, load.impulse, 1.);
            loss += load.loss;
        }
        momentum[1] -= mass * GRAVITY * finish.time;
        for i in 0..3 {
            near(momentum[i], mass * finish.velocity[i]);
        }
        assert!(
            loss > 0.
                && loss
                    < 0.5 * mass * dot(v, v)
                        + mass * GRAVITY * (contact.first.centre[1] - finish.centre[1])
        );
        let middle = contact.at(finish.time * 0.5);
        assert!(middle.centre[0] > 30. && middle.centre[0] < finish.centre[0]);
        results.push(contact.end());
    }
    assert_eq!(results, [EntryEnd::Clear, EntryEnd::Submerged]);
}

#[test]
fn a_falling_crates_pressure_and_entry_are_unchanged_in_a_moving_frame() {
    let faces = shell([0.2, 0.1, 0.3], 0.07);
    let at = |u| {
        let mut s = pool();
        s.sample.velocity[0] = u;
        WaterEntry::from_touch(&faces, [0.; 2], [u, -3., 0.], 35., &s).unwrap()
    };
    let a = at(0.);
    let b = at(5.);
    for (x, y) in a.loads().zip(b.loads()) {
        near(x.loss, y.loss);
        near(x.time, y.time);
        near(x.place[0] + 5. * x.time, y.place[0]);
        for i in 0..3 {
            near(x.impulse[i], y.impulse[i]);
        }
    }
    near(a.last().centre[1], b.last().centre[1]);
    near(a.last().time, b.last().time);
    assert_eq!(a.end(), b.end());
}

#[test]
fn touching_from_below_or_over_dry_ground_has_no_entry() {
    let faces = shell([1.; 3], 0.);
    for s in [pool(), Surface::default()] {
        assert!(WaterEntry::from_touch(&faces, [0.; 2], [0., 1., 0.], 18., &s).is_err());
    }
    assert!(
        WaterEntry::from_touch(&faces, [0.; 2], [0., -1., 0.], 18., &Surface::default()).is_err()
    );
}

#[test]
fn even_a_light_flat_box_cannot_gain_energy_by_hitting_still_water() {
    for tilt in [-0.62, -0.02, 0., 0.02, 0.42, 1.52] {
        let faces = shell([0.13, 0.008, 0.092], tilt);
        for density in [12., 64., 480., 900., 2100., 7800.] {
            let mass = density * 8. * 0.13 * 0.008 * 0.092;
            for x in [0., 1.5, 9.] {
                for w in [0.2, 1.3, 5., 26.] {
                    let v = [x, -w, 0.];
                    let motion =
                        WaterEntry::from_touch(&faces, [4.3, 8.], v, mass, &pool()).unwrap();
                    let end = motion.last();
                    let available = mass
                        * (0.5 * dot(v, v) + GRAVITY * (motion.first.centre[1] - end.centre[1]));
                    let kinetic = 0.5 * mass * dot(end.velocity, end.velocity);
                    let heat = motion.loads().map(|load| load.loss).sum::<f64>();
                    assert!(
                        kinetic <= available * 1.00001
                            && heat >= 0.
                            && kinetic + heat <= available * 1.0002,
                        "attack {tilt} density {density} incoming {v:?}: {kinetic} + {heat} of {available} at {end:?}"
                    );
                }
            }
        }
    }
}
