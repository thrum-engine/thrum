//! A launch that was moving before the first endpoint should carry
//! the pressure waves of a launch that actually drove up to that point.
use super::{Fixture, Limits, current, terrain};
use thrum_water::interaction::Waterplane;

fn launch(place: [f64; 2]) -> Waterplane {
    Waterplane {
        id: 8,
        place,
        heading: 3_f64.atan2(4.),
        half_extent: [2.4, 0.9],
        spread: 0.5,
        force: 18_000.,
    }
}

#[test]
fn the_opening_field_agrees_with_a_travelled_course() {
    compare_course(terrain(|_| -32.), [4., 3.]);
    // Run across a chart with a following current and a different speed.
    compare_course(current(1.7), [5.1, 2.55]);
}

fn compare_course(map: thrum_water_model::Map, v: [f64; 2]) {
    let Some(mut f) = Fixture::new_base(map, Limits::default()) else {
        return;
    };
    let boat = launch([0.; 2]);
    f.mailbox()
        .post_moving_hulls(0, Some(8), Vec::new(), [(boat, boat.force, v)]);
    f.discard(0);
    f.draw(0);
    let initial = f.read();
    let [a, b] = initial.endpoint.endpoints;
    assert_eq!([a.tick, b.tick], [0; 2]);
    assert_eq!(a.offsets, b.offsets);
    f.capture();
    f.move_camera(-9.);
    f.draw(0);
    assert!(
        f.read().cells == initial.cells,
        "camera or capture advanced the field"
    );

    // Approach the same point from an ordinary settled start,
    // posting every pressure and never supplying a velocity to the solver.
    f.timeline(2);
    for tick in 0..=216_u32 {
        let age = f64::from(216 - tick) / 60.;
        let plane = launch(v.map(|u| -u * age));
        f.mailbox()
            .post_hulls(u64::from(tick), Some(8), Vec::new(), [(plane, plane.force)]);
        if tick % 2 == 0 {
            f.draw(u64::from(tick));
        }
    }
    let travelled = f.read();
    let mut error = [0_f64; 2];
    let mut energy = [0_f64; 2];
    // Compare height and both components of the derivative of potential
    // over the last two hull lengths, including the shoulders on either side.
    for i in -32_i16..=12 {
        for j in -16_i16..=16 {
            let (x, z) = (0.25 * f32::from(i), 0.25 * f32::from(j));
            let p = [0.8 * x - 0.6 * z, 0.6 * x + 0.8 * z];
            let h = [initial.height(p), travelled.height(p)];
            let [u, w] = initial.horizontal_velocity(p);
            let [a, b] = travelled.horizontal_velocity(p);
            for (component, found, expected) in [(0, h[0], h[1]), (1, u, a), (1, w, b)] {
                error[component] += f64::from(found - expected).powi(2);
                energy[component] += f64::from(expected).powi(2);
            }
        }
    }
    let rms = [0, 1].map(|i| (error[i] / energy[i]).sqrt());
    assert!(energy.into_iter().all(|v| v > 1.), "{energy:?}");
    // The weighted finite course omits waves from more distant travel.
    assert!(rms.into_iter().all(|v| v < 0.12), "{rms:?}");

    // Start the same voyage at a later clock after the window followed
    // the previous course. No drift direction or old pressure may leak in.
    f.timeline(3);
    f.mailbox()
        .post_moving_hulls(216, Some(8), Vec::new(), [(boat, boat.force, v)]);
    f.draw(216);
    let sought = f.read();
    for level in 0..2 {
        assert_eq!(
            sought.endpoint.endpoints[1].origins[level],
            initial.endpoint.endpoints[1].origins[level]
        );
        assert!(
            sought.level(level) == initial.level(level),
            "retained a pressure at level {level}"
        );
    }
}

#[test]
fn moving_starts_respect_current_and_connected_water() {
    let boat = launch([0.; 2]);
    {
        let Some(mut f) = Fixture::new_base(current(2.), Limits::default()) else {
            return;
        };
        for (timeline, velocity, reference) in [
            (1, [2., 0.], boat.force),
            (2, [4., 3.], 0.),
            (3, [0., 0.], boat.force),
            (4, [f64::NAN, 0.], boat.force),
            (5, [4., 3.], boat.force),
        ] {
            f.timeline(timeline);
            f.mailbox()
                .post_moving_hulls(0, Some(8), Vec::new(), [(boat, reference, velocity)]);
            f.draw(0);
            let field = f.read();
            assert!(field.cells.iter().flatten().all(|v| v.is_finite()));
            let quiet = field.level(0).iter().flatten().all(|&v| v == 0.);
            assert_eq!(quiet, timeline != 5, "opening {timeline}");
        }
    }
    let Some(mut f) = Fixture::new_base(
        terrain(|x| if x.abs() < 2. { 2. } else { -32. }),
        Limits::default(),
    ) else {
        return;
    };
    let vessel = launch([6., 0.]);
    f.mailbox()
        .post_moving_hulls(0, Some(8), Vec::new(), [(vessel, vessel.force, [0., -5.])]);
    f.draw(0);
    let field = f.read();
    let mut near = 0_f32;
    for z in -8_i16..=16 {
        let p = f32::from(z) * 0.5;
        let h = field.height([-6., p]);
        assert!(h.abs() < 1e-6, "wake crossed the dry ridge at {p}: {h}");
        near = near.max(field.height([6., p]).abs());
    }
    assert!(near > 0.01, "wake did not reach its own side: {near}");
}
