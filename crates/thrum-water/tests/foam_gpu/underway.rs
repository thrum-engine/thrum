//! At the very first endpoint, when no live step could have left a wake.
use super::{Fixture, current, patch, terrain};
use thrum_water::foam::{Contact, Hull, Propeller, Waterline};

fn driven(x: f32, speed: f32) -> Contact {
    Contact {
        hull: Hull {
            place: [x, 0.],
            forward: [1., 0.],
            extent: [2., 0.8],
            velocity: [speed, 0.],
            drag_power: 24_000.,
        },
        propeller: Some(Propeller {
            thrust: [6_000., 0.],
            depth: 0.4,
        }),
        waterline: Some(Waterline {
            transom: 0.63,
            areas: [2.8, 2.45],
            yaw: 0.,
        }),
    }
}

#[test]
fn wash_follows_the_initial_wet_course_once() {
    // A transverse causeway with open sea on both sides. The same
    // declaration owns both stretches, so a body check alone cannot pass.
    let map = terrain(|x| if (-1.0..=1.0).contains(&x) { 2. } else { -8. });
    let Some(mut f) = Fixture::new_foam(map, None, [0.; 2]) else {
        return;
    };
    let contacts = f.contacts.clone().expect("foam");
    let hull = driven(10., 4.);
    contacts.post_contacts(0, [hull]);
    f.discard(0);
    f.draw(0);
    let (w, first) = f.foam();
    assert_eq!(w.report.ticks, [0; 2]);
    assert_eq!(w.report.dropped_ticks, 0);
    let air = patch(&f, 0);
    let film = patch(&f, 1);
    let old = patch(&f, 2);
    eprintln!("Initial air {air:?}, film {film:?}, aged {old:?}");
    assert!(air.mass > 1. && film.mass > 1. && old.mass > 0.1);
    assert!(air.centre[0] < 8. && air.centre[1].abs() < 0.1);
    assert!(old.centre[0] < film.centre[0]);
    for level in 0..2 {
        let start = (w.banks[1] * 2 + level) * (w.side as usize).pow(2);
        let mut wet = 0.;
        let mut blocked = 0.;
        for j in 0..w.active_side {
            for i in 0..w.active_side {
                let x = f64::from(w.origins[1][level][0])
                    + (f64::from(i) + 0.5) * f64::from(w.spacing[level]);
                let stocks = first[start + (j * w.side + i) as usize];
                assert!(
                    stocks.iter().all(|v| (0.0..=1.).contains(v))
                        && stocks[1] + stocks[2] <= 1.00001
                );
                let mass = stocks.into_iter().sum::<f32>();
                if x < 1. {
                    blocked += mass;
                }
                if (3.0..8.).contains(&x) {
                    wet += mass;
                }
            }
        }
        assert!(
            wet > 0.01 && blocked == 0.,
            "level {level}, wetted {wet}, across land {blocked}"
        );
    }
    contacts.post_contacts(0, [driven(-7., 4.)]);
    f.capture();
    f.move_camera(5.);
    f.draw(0);
    assert_eq!(f.foam().1, first);
    f.timeline(2);
    contacts.post_contacts(0, [driven(10., 0.)]);
    f.draw(0);
    assert_eq!(patch(&f, 0).mass, 0.);
    assert_eq!(patch(&f, 1).mass, 0.);
}

#[test]
fn a_hull_carried_with_the_stream_has_no_initial_wash() {
    let Some(mut f) = Fixture::new_foam(current(2.), None, [0.; 2]) else {
        return;
    };
    let contacts = f.contacts.clone().expect("foam");
    f.foam_quality("water.foam_level_size", 128);
    contacts.post_contacts(0, [driven(0., 2.)]);
    f.draw(0);
    assert_eq!(patch(&f, 0).mass, 0.);
    assert_eq!(patch(&f, 1).mass, 0.);
    f.timeline(2);
    contacts.post_contacts(0, [driven(0., 6.)]);
    f.draw(0);
    assert_eq!(f.foam().0.active_side, 128);
    let start = patch(&f, 0);
    assert!(start.mass > 1. && start.centre[0] < -2., "{start:?}");
    f.draw(2);
    let moved = patch(&f, 0);
    assert!(
        moved.mass < start.mass && moved.centre[0] > start.centre[0],
        "{moved:?}"
    );
}
