use super::*;

fn wet(level: f64) -> Surface {
    let mut surface = Surface {
        wet: true,
        ..Surface::default()
    };
    surface.sample.height = level;
    surface
}

fn cube(motion: BodyMotion, water: &Surface) -> WaterLoad {
    // Wound outward. Span two metres along each axis.
    let mut load = WaterLoad::default();
    for axis in 0..3 {
        for sign in [-1., 1.] {
            let [a, b, c, d] = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]].map(|[u, v]| {
                let mut p = motion.centre;
                p[axis] += sign;
                p[(axis + 1) % 3] += sign * u;
                p[(axis + 2) % 3] += v;
                p
            });
            for face in [[a, b, c], [a, c, d]] {
                load.add_face(motion, face, [motion.centre[0], motion.centre[2]], water);
            }
        }
    }
    load
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 2.0e-8 * b.abs().max(1.), "{a} vs {b}");
}
fn same(a: Vector, b: Vector) {
    for i in 0..3 {
        near(a[i], b[i]);
    }
}

#[test]
fn wet_volume_supports_the_body_and_stops_growing_at_full_immersion() {
    let body = BodyMotion {
        centre: [-412.75, 3., 91.],
        ..BodyMotion::default()
    };
    for (level, volume, area) in [
        (0., 0., 0.),
        (2., 0., 0.),
        (2.4, 1.6, 7.2),
        (3., 4., 12.),
        (3.9, 7.6, 19.2),
        (5., 8., 24.),
        (90., 8., 24.),
    ] {
        let load = cube(body, &wet(level));
        near(load.wet_area, area);
        same(load.force, [0., WATER_DENSITY * GRAVITY * volume, 0.]);
        same(load.torque, [0.; 3]);
        assert_eq!(load.pressure_centre(), None);
        assert_eq!(load.dissipation, 0.);
    }
    let dry = Surface {
        wet: false,
        ..wet(5.)
    };
    assert_eq!(cube(body, &dry).wet_area, 0.);
}

#[test]
fn swept_water_preserves_the_two_signs_and_uses_motion_relative_to_the_flow() {
    let motion = BodyMotion {
        centre: [28., 3., -4.],
        velocity: [2., 0., 0.],
        ..BodyMotion::default()
    };
    let mut water = wet(3.);
    let load = cube(motion, &water);
    let sweeps = load.displacements(0.125).collect::<Vec<_>>();
    assert_eq!(sweeps.len(), 2);
    for (sign, v) in [1., -1.].into_iter().zip(sweeps) {
        near(v.volume, 0.5 * sign);
        near(v.depth, 0.5);
        near(v.place[0], 28. + sign);
        near(v.place[1], -4.);
    }
    water.sample.velocity = motion.velocity;
    assert_eq!(cube(motion, &water).displacements(0.125).count(), 0);
    water.sample.velocity[1] = 0.5;
    let vertical = cube(motion, &water);
    let mut list = vertical.displacements(0.1);
    let up = list.next().unwrap();
    near(up.volume, 4. * 0.5 * 0.1);
    near(up.depth, 1.);
    assert!(list.next().is_none());
}

#[test]
fn horizontal_drag_does_not_move_vertical_support_to_the_side_of_a_box() {
    for speed in [-3., 0., 2.] {
        let body = BodyMotion {
            centre: [8.0e5, 9., -4.1e5],
            velocity: [speed, 0., 0.],
            ..BodyMotion::default()
        };
        let load = cube(body, &wet(9.));
        let [x, y, z] = body.centre;
        same(load.vertical.mean, [x, y - 1., z]);
        same(load.vertical.covariance(), [1. / 3., 0., 1. / 3.]);
        near(load.vertical.weight, 4. * WATER_DENSITY * GRAVITY);
        if speed != 0. {
            near(load.pressure_centre().unwrap()[0] - x, speed.signum());
            assert!(load.dynamic[0] * speed < 0.);
        }
    }
}

#[test]
fn a_sloping_waterline_moves_the_pressure_centre_inside_a_clipped_gate() {
    let mut water = wet(0.);
    water.sample.slope[0] = 1.;
    let mut load = WaterLoad::default();
    // In z=0 with outward normal +z. Only y <= x and x+y <= 1 is wet.
    // The head is x-y and its centroid is at (5/8, 1/8).
    load.add_face(
        BodyMotion::default(),
        [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        [0.; 2],
        &water,
    );
    let force = WATER_DENSITY * GRAVITY / 12.;
    same(load.force, [0., 0., -force]);
    same(load.torque, [-0.125 * force, 0.625 * force, 0.]);
    near(load.wet_area, 0.25);
}

#[test]
fn drifting_with_water_has_no_drag_and_changing_frame_cannot_change_a_load() {
    let stream = [3.5, -1., 2.8];
    let mut water = wet(0.2);
    water.sample.velocity = stream;
    let carried = BodyMotion {
        velocity: stream,
        ..BodyMotion::default()
    };
    let load = cube(carried, &water);
    same(load.dynamic, [0.; 3]);
    assert_eq!(load.dissipation, 0.);
    let fixed = cube(BodyMotion::default(), &water);
    let moving = cube(
        BodyMotion {
            velocity: stream.map(|v| -v),
            ..BodyMotion::default()
        },
        &wet(0.2),
    );
    same(fixed.force, moving.force);
    same(fixed.torque, moving.torque);
    same(fixed.dynamic, moving.dynamic);
    assert!(fixed.dissipation > 0.);
    near(fixed.dissipation, dot(stream, fixed.dynamic));
    near(fixed.dissipation, moving.dissipation);
}

#[test]
fn rotation_dissipates_work_even_when_the_centre_is_still() {
    let body = BodyMotion {
        angular: [0., 4., 0.],
        ..BodyMotion::default()
    };
    let load = cube(body, &wet(2.));
    assert!(load.torque[1] < 0.);
    near(load.dissipation, -dot(body.angular, load.torque));
    assert!(load.pressure_centre().is_some());
}

#[test]
fn the_same_face_planes_or_brakes_according_to_its_orientation_and_flow() {
    // A right triangle of area 1/2, almost grazing the pool.
    // The projected velocity is 2 m/s, speed is 10 m/s.
    let s = 0.2;
    let c = (1.0_f64 - s * s).sqrt();
    let base = [[0., 0., 0.], [c, s, 0.], [0., 0., 1.]];
    let wet_face = |speed, level, mirror: f64| {
        let face = base.map(|[x, y, z]| [mirror * x, y, mirror * z]);
        let mut load = WaterLoad::default();
        load.add_face(
            BodyMotion {
                velocity: [speed, 0., 0.],
                ..BodyMotion::default()
            },
            face,
            [0., 0.],
            &wet(level),
        );
        load
    };
    let sliding = wet_face(10., s, 1.);
    let backwards = wet_face(-10., s, 1.);
    let turned = wet_face(-10., s, -1.);
    same(backwards.dynamic, [0.; 3]);
    same(
        turned.dynamic,
        [-sliding.dynamic[0], sliding.dynamic[1], 0.],
    );
    near(sliding.dissipation, -10. * sliding.dynamic[0]);
    assert!(sliding.dynamic[1] > 0. && sliding.dynamic[0] < 0.);
    near(sliding.dynamic[1] * s, -sliding.dynamic[0] * c);
    assert!(sliding.dynamic[1] > wet_face(10., 8., 1.).dynamic[1]);
    let [x, y, z] = sliding.pressure_centre().unwrap();
    near(y * c, x * s);
    assert!(x > 0. && z > 0. && x / c + z < 1.);
}

#[test]
fn tilt_pushes_sideways_and_the_same_load_balances_the_body_and_water() {
    let motion = BodyMotion {
        centre: [25., -3., 84.],
        velocity: [-1., 2., 4.],
        angular: [0.5, -0.75, 0.3],
    };
    let mut surface = wet(-3.);
    surface.sample.slope = [0.1, -0.2];
    let still = cube(
        BodyMotion {
            centre: motion.centre,
            ..BodyMotion::default()
        },
        &surface,
    );
    // Integral of minus the pressure gradient over the four displaced
    // cubic metres. The tilted water plane passes through the centre.
    same(
        still.force,
        [-0.1, 1., 0.2].map(|v| v * 4. * GRAVITY * WATER_DENSITY),
    );
    let current = [0.5, 0.25, 2.];
    surface.sample.velocity = current;
    let load = cube(motion, &surface);
    let loss = dot(offset(current, motion.velocity), load.dynamic)
        - dot(motion.angular, offset(load.torque, still.torque));
    near(loss, load.dissipation);
    assert!(loss > 0.);
}

#[test]
fn the_pressure_footprint_follows_a_plate_at_any_heading_far_from_the_origin() {
    for theta in [0_f64, 0.6, -1.2] {
        let (s, c) = theta.sin_cos();
        let body = BodyMotion {
            centre: [273_000., -0.1, -812_000.],
            velocity: [0., -2., 0.],
            ..BodyMotion::default()
        };
        let [a, b, d, e] = [[-1., -0.25], [1., -0.25], [1., 0.25], [-1., 0.25]]
            .map(|[u, v]| along(body.centre, [c * u - s * v, 0., s * u + c * v], 1.));
        let mut load = WaterLoad::default();
        for face in [[a, b, d], [a, d, e]] {
            load.add_face(body, face, [body.centre[0], body.centre[2]], &wet(0.));
        }
        same(load.pressure_centre().unwrap(), body.centre);
        // Uniform load. A rectangle has variance side²/12 along each axis.
        let (wide, narrow) = (1. / 3., 1. / 48.);
        same(
            load.pressure_spread(),
            [
                c * c * wide + s * s * narrow,
                s * c * (wide - narrow),
                s * s * wide + c * c * narrow,
            ],
        );
    }
}
