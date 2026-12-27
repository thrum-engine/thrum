use super::super::tests::shell;
use super::*;

#[test]
fn free_heave_has_the_period_and_decay_of_the_oes_reference_sphere() {
    // OES Task 10.1, Nielsen et al., 2018, tables 1 and 2.
    let mut solid = TranslatingSolid::ellipsoid(
        [[5., 0., 0.], [0., 5., 0.], [0., 0., 5.]],
        16,
        261_800.,
        [0., 0.25, 0.],
        [0.; 3],
    )
    .unwrap();
    let sea = Surface {
        depth: f64::INFINITY,
        ..pool()
    };
    let mut peaks = Vec::new();
    let mut rising = false;
    for i in 1..=840 {
        solid.advance(1. / 60., [0.; 2], &sea, None).unwrap();
        let p = solid.at(1.);
        if rising && p.velocity[1] <= 0. {
            peaks.push((f64::from(i) / 60., p.centre[1]));
        }
        rising = p.velocity[1] > 0.;
        if peaks.len() == 3 {
            break;
        }
    }
    assert_eq!(peaks.len(), 3);
    let period = 0.5 * (peaks[2].0 - peaks[0].0);
    let decay = ((peaks[0].1 - peaks[1].1) / (peaks[1].1 - peaks[2].1)).ln() / period;
    assert!((period / 4.384 - 1.).abs() < 0.05);
    assert!((decay / 0.12 - 1.).abs() < 0.3);
}

fn pool() -> Surface {
    Surface {
        depth: 3.,
        wet: true,
        ..Surface::default()
    }
}

#[test]
fn the_bed_stops_descent_but_cannot_hold_a_buoyant_box_down() {
    for rate in [30u32, 60, 120] {
        let dt = 1. / f64::from(rate);
        let mut solid = block(6.);
        let bed = -0.22;
        let mut touched = false;
        for _ in 0..15 * rate {
            solid.advance(dt, [0.; 2], &pool(), Some(bed)).unwrap();
            let y = solid.at(1.).centre[1];
            assert!(y >= bed + 0.1 - 1.0e-9);
            touched |= solid
                .frame
                .iter()
                .any(|k| (k.point.centre[1] - (bed + 0.1)).abs() < 1.0e-9);
        }
        assert!(touched);
        assert!(!solid.stopped());
        assert!((solid.at(1.).centre[1] + 0.05).abs() < 0.005);
    }
}

#[test]
fn rising_water_refloats_grounded_cargo_and_a_retreating_bed_releases_it() {
    let bed = -0.1;
    let mut solid = block(6.);
    for _ in 0..60 {
        solid
            .advance(1. / 60., [0.; 2], &pool(), Some(bed))
            .unwrap();
    }
    assert!(solid.stopped());
    let mut tide = pool();
    tide.sample.height = 0.06;
    tide.sample.height_dt = 1.;
    solid.advance(0.06, [0.; 2], &tide, Some(bed)).unwrap();
    assert!(solid.at(0.8).centre[1].abs() < 1.0e-10);
    assert!(!solid.stopped());
    assert!(solid.at(1.).velocity[1] > 0.);
    let mut dense = block(16.);
    for _ in 0..60 {
        dense
            .advance(1. / 60., [0.; 2], &pool(), Some(bed))
            .unwrap();
    }
    assert!(dense.stopped());
    dense
        .advance(0.1, [0.; 2], &pool(), Some(bed - 0.25))
        .unwrap();
    assert!(!dense.stopped());
    assert!(dense.at(1.).centre[1] < -0.01);
}
fn block(mass: f64) -> TranslatingSolid {
    TranslatingSolid::new(shell([0.1; 3], 0.), mass, [0., 0.4, 0.], [0.; 3]).unwrap()
}

#[test]
fn the_same_box_settles_at_its_displaced_volume_or_on_the_bed() {
    for (mass, expected, rest) in [
        (2., 0.05, false),
        (4., 0., false),
        (6., -0.05, false),
        (16., -2.9, true),
    ] {
        let mut solid = block(mass);
        let mut impacts = 0;
        let mut peak = 0.0_f64;
        for i in 0..900 {
            solid
                .advance(1. / 60., [0.; 2], &pool(), Some(-3.))
                .unwrap();
            if i >= 660 {
                peak = peak.max((solid.at(1.).centre[1] - expected).abs());
            }
            impacts += solid.entries().count();
            if solid.stopped() {
                break;
            }
        }
        let p = solid.at(1.);
        assert!(peak < 0.002);
        assert!((p.centre[1] - expected).abs() < 0.005);
        assert!(p.velocity[1].abs() < 0.05);
        assert_eq!(solid.stopped(), rest);
        assert!(impacts >= 1);
    }
}

#[test]
fn a_thin_film_cannot_spend_pressure_or_move_the_solid_beyond_the_bed() {
    let mut solid = block(12.);
    let mut hits = 0;
    for _ in 0..30 {
        solid
            .advance(1. / 60., [0.; 2], &pool(), Some(-0.02))
            .unwrap();
        for (_, hit) in solid.entries() {
            hits += 1;
            assert_eq!(hit.end(), EntryEnd::Wet);
            assert!((hit.last().centre[1] - 0.08).abs() < 1e-8);
        }
        for f in [0., 0.25, 0.5, 0.75, 1.] {
            assert!(solid.at(f).centre[1] >= 0.08 - 1e-8);
        }
        if solid.stopped() {
            break;
        }
    }
    assert!(solid.stopped());
    assert_eq!(hits, 1);
}

#[test]
fn the_waterline_is_stationary_when_displaced_water_already_balances_the_load() {
    for kg in [2., 4., 6.] {
        let start = 0.1 - kg / (0.04 * crate::WATER_DENSITY);
        let mut solid =
            TranslatingSolid::new(shell([0.1; 3], 0.), kg, [0., start, 0.], [0.; 3]).unwrap();
        for _ in 0..120 {
            solid
                .advance(1. / 60., [0.; 2], &pool(), Some(-3.))
                .unwrap();
            assert!(solid.entries().next().is_none());
            assert_eq!(
                solid.frame.len(),
                2,
                "a balanced body needs one integration step"
            );
        }
        let p = solid.at(1.);
        assert!(
            (p.centre[1] - start).abs() < 1e-12 && p.velocity[1].abs() < 1e-12,
            "{p:?}"
        );
    }
}
