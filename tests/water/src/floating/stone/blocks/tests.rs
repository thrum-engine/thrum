use super::*;
use thrum_dynamics3d::ContactTarget;

fn lake() -> Group {
    let bed = Bed::new([FOCUS[0] - 4., FOCUS[1] - 4.], 1., [9, 9], vec![-2.; 81]).unwrap();
    Group::new(0., &bed)
}

fn still(_: [f64; 2]) -> (Surface, Option<f64>) {
    (
        Surface {
            wet: true,
            depth: 2.,
            ..Surface::default()
        },
        Some(-2.),
    )
}

#[test]
fn ballast_sets_draft_until_the_floor_carries_the_excess() {
    let mut group = lake();
    let mut peak = [0_f64; 4];
    let mut avg = [0_f64; 4];
    for tick in 1..=900 {
        group.step(tick, 1. / 60., &[], still);
        for (i, p) in group.poses(1.).enumerate() {
            let y = p.centre.y;
            assert!(y > -1.82, "fell through bed at {tick}: {y}");
            if tick > 660 {
                let err = y - [0.1, 0., -0.1, -1.8][i];
                peak[i] = peak[i].max(err.abs());
                avg[i] += err / 240.;
            }
        }
    }
    eprintln!("mean error {avg:?} peak {peak:?}");
    assert!(avg.iter().all(|v| v.abs() < 0.005));
    assert!(peak.iter().all(|v| v.abs() < 0.025));
}

#[test]
fn floating_hulls_collide_before_their_centres_cross() {
    let mut group = lake();
    group.bodies.truncate(2);
    group.hulls.truncate(2);
    for (i, side) in [-1., 1.].into_iter().enumerate() {
        let body = &mut group.bodies[i].body;
        body.position = vector([
            FOCUS[0] + 0.3 * side,
            0.1 - 0.1 * (side + 1.) * 0.5,
            FOCUS[1],
        ]);
        body.linear = vector([-side * 0.8, 0., 0.]);
    }
    let mut touched = false;
    let mut closest = f64::INFINITY;
    for tick in 1..=180 {
        group.step(tick, 1. / 60., &[], still);
        touched |= group
            .contacts
            .entries()
            .iter()
            .any(|e| matches!(e.key.target, ContactTarget::BodyPart { .. }));
        let separation =
            world(group.bodies[1].body.position) - world(group.bodies[0].body.position);
        closest = closest.min(separation.x);
    }
    assert!(touched && closest > SIDE - 0.02, "{touched} {closest}");
}
