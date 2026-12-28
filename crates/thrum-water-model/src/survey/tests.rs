use super::survey_current;
use crate::{Bed, Chop, FlowSample, GRAVITY, WATER_DENSITY};

fn measured(levels: Vec<f64>, currents: Vec<[f64; 2]>) -> FlowSample {
    FlowSample {
        levels,
        currents,
        gains: Vec::new(),
        loss: vec![42.],
    }
}

#[test]
fn pressure_raises_a_stagnation_point_and_draws_down_the_shoulders() {
    // A metre-deep channel carrying 6 m³/s round a central island.
    let mut depth = vec![1.; 7 * 17];
    for z in 6..11 {
        depth[z * 7 + 3] = 0.;
    }
    let bed = Bed::new([0.; 2], 0.5, [7, 17], depth.iter().map(|d| -d).collect()).unwrap();
    let v = survey_current([7, 17], 0.5, &depth, 6.).unwrap();
    let mut forward = measured(vec![0.; depth.len()], v.clone());
    let mut reverse = forward.clone();
    for u in &mut reverse.currents {
        *u = u.map(|x| -x);
    }
    forward.fit_pressure(&bed).unwrap();
    reverse.fit_pressure(&bed).unwrap();
    // Centripetal acceleration is unchanged if the flow reverses.
    assert_eq!(forward.levels, reverse.levels);
    assert!(forward.levels.iter().sum::<f64>().abs() < 1e-12);
    for (i, &d) in depth.iter().enumerate() {
        let h = forward.levels[i];
        assert!(h.abs() <= 0.25 * d + 1e-12);
        for k in 0..2 {
            let flux = forward.currents[i][k] * (d + h);
            assert!((flux - d * v[i][k]).abs() < 1e-12);
        }
    }
    assert!(forward.levels[5 * 7 + 3] > 0.01);
    assert!(forward.levels[6 * 7 + 2] < -0.01);
}

#[test]
fn straight_shear_has_no_turning_head_and_invalid_fits_are_atomic() {
    let bed = Bed::new([0.; 2], 1., [3, 4], vec![-1.; 12]).unwrap();
    let mut flow = measured(vec![0.; 12], [[0., 1.], [0., 3.], [0., 1.]].repeat(4));
    let before = flow.clone();
    flow.fit_pressure(&bed).unwrap();
    assert_eq!(flow, before);
    flow.currents[11][0] = f64::MAX;
    let invalid = flow.clone();
    assert!(flow.fit_pressure(&bed).is_err());
    assert_eq!(flow, invalid);
}

#[test]
fn breaking_waves_respect_the_work_depth_and_time_in_the_roller() {
    let chop = Chop::default();
    let gains = [0.6, 0.42];
    let variance =
        |[x, y]: [f64; 2]| (x * chop.band_rms[0]).powi(2) + (y * chop.band_rms[1]).powi(2);
    assert_eq!(chop.with_breaking(gains, 1., 1., 0.), gains);
    assert_eq!(chop.with_breaking(gains, 0., 1., 100.), gains);
    let energy = |v: f64| {
        let next = chop.with_breaking(gains, 1., v, 600.);
        assert_eq!(next[0], gains[0]);
        WATER_DENSITY * GRAVITY * (variance(next) - variance(gains))
    };
    assert!((energy(1.) - 0.12 * 600. / GRAVITY.sqrt()).abs() < 1e-8);
    assert!((energy(4.) - 2. * energy(8.)).abs() < 1e-8);
    let full = chop.with_breaking(gains, 0.3, 1., 1e8);
    assert!((4. * variance(full).sqrt() - 0.6 * 0.3).abs() < 1e-9);
}

#[test]
fn survey_power_has_the_same_units_both_ways_on_either_axis_at_any_spacing() {
    for step in [0.25, 1.] {
        for axis in 0..2 {
            for sign in [-1., 1.] {
                let along = |i: usize| if axis == 0 { i % 3 } else { i / 3 };
                let levels: Vec<_> = (0..9)
                    .map(|i| 2. - sign * step * 0.02 * [0., 1., 2.][along(i)])
                    .collect();
                let bed = Bed::new(
                    [0.; 2],
                    step,
                    [3, 3],
                    levels.iter().map(|h| h - 1.).collect(),
                )
                .unwrap();
                let mut v = [0.; 2];
                v[axis] = sign;
                let mut flow = measured(levels, vec![v; 9]);
                flow.estimate_loss(&bed, 0.04, Chop::default()).unwrap();
                for (i, p) in flow.loss.iter().enumerate() {
                    let inlet = along(i) == if sign > 0. { 0 } else { 2 };
                    let expected = if inlet {
                        0.
                    } else {
                        WATER_DENSITY * GRAVITY * (0.02 - 0.04_f64.powi(2))
                    };
                    assert!((p - expected).abs() < 1e-8, "{p} vs {expected}");
                }
            }
        }
    }
}

#[test]
fn a_rated_chute_only_spends_the_remaining_head_on_breaking() {
    // At 12% grade, choose roughness for uniform flow. The first
    // 7.5% feeds chop. The remaining 4.5% breaks the surface.
    let q = 0.15;
    let depths = [0.1_f64, 0.3];
    for d in depths {
        let v = q / d;
        let n = (0.12 * d.powf(4. / 3.)).sqrt() / v;
        let bed = Bed::new([0.; 2], 1., [2, 2], vec![-d, -d, -0.12 - d, -0.12 - d]).unwrap();
        let mut flow = measured(vec![0., 0., -0.12, -0.12], vec![[0., v]; 4]);
        flow.estimate_loss(&bed, n, Chop::default()).unwrap();
        assert!((flow.loss[2] - 66.2175).abs() < 1e-8);
        // Friction alone cannot supply extra breaking on a level survey.
        flow.levels.fill(0.);
        flow.estimate_loss(&bed, n, Chop::default()).unwrap();
        assert_eq!(flow.loss, [0.; 4]);
    }
}

#[test]
fn a_constriction_cannot_spend_the_acceleration_twice_or_borrow_from_another_arm() {
    // Equal discharge on each side of a dry bar. The left arm
    // slows down. The right speeds up and slows back to its inlet
    // velocity, leaving no net power for foam in that arm.
    let bed = Bed::new(
        [0.; 2],
        1.,
        [3, 3],
        vec![-0.5, 1., -1., -1., 1., -0.5, -1., 1., -1.],
    )
    .unwrap();
    let mut flow = measured(
        vec![0.; 9],
        vec![
            [0., 2.],
            [0.; 2],
            [0., 1.],
            [0., 1.],
            [0.; 2],
            [0., 2.],
            [0., 1.],
            [0.; 2],
            [0., 1.],
        ],
    );
    flow.estimate_loss(&bed, 0., Chop::default()).unwrap();
    for (i, p) in flow.loss.iter().enumerate() {
        let expected = if i == 3 {
            WATER_DENSITY * (4. - 1.) / 2.
        } else {
            0.
        };
        assert!((p - expected).abs() < 1e-9);
    }
}

#[test]
fn a_bad_measurement_does_not_replace_the_supplied_losses() {
    let bed = Bed::new([0.; 2], 1., [2, 2], vec![-1.; 4]).unwrap();
    let flow = measured(vec![0.; 4], vec![[1., 0.]; 4]);
    for i in 0..8 {
        let mut broken = flow.clone();
        let mut n = 0.04;
        let mut chop = Chop::default();
        match i {
            0 => broken.currents.truncate(3),
            1 => broken.levels.clear(),
            2 => broken.currents[3][0] = f64::MAX,
            3 => broken.levels[3] = f64::NAN,
            4 => broken.levels[2] = -1.,
            5 => chop.height = f64::INFINITY,
            6 => n = f64::NAN,
            _ => n = -0.01,
        }
        assert!(broken.estimate_loss(&bed, n, chop).is_err());
        assert_eq!(broken.loss, flow.loss);
    }
}

#[test]
fn straight_strips_share_discharge_by_conveyance_in_either_direction() {
    // At depth 8, the transport per unit width is 32 times that
    // of a 1 m strip. A second 1 m strip lies beyond a dry island.
    let depths = [1., 8., 0., 1.].repeat(9);
    for sign in [-1., 1.] {
        let v = survey_current([4, 9], 0.5, &depths, 17. * sign).unwrap();
        for row in v.as_chunks::<4>().0 {
            for (&[u, w], expected) in row.iter().zip([1., 4., 0., 1.]) {
                assert!(u.abs() < 1.0e-9);
                assert!((w - sign * expected).abs() < 1.0e-9);
            }
        }
    }
}

#[test]
fn a_constriction_changes_the_split_even_farther_upstream() {
    // Nothing crosses the island. Its left arm gets shallower and
    // narrower downstream. A row-by-row rating would teleport water
    // between arms here.
    let mut depth = vec![1.; 11 * 15];
    for j in 3..12 {
        depth[j * 11 + 5] = 0.;
    }
    let split = |d: &[f64]| {
        let v = survey_current([11, 15], 1., d, 10.).unwrap();
        let flux = |row: usize, cols: std::ops::Range<usize>| {
            cols.map(|x| {
                let i: usize = 11 * row + x;
                v[i][1] * d[i]
            })
            .sum::<f64>()
        };
        for z in 0..15 {
            assert!((flux(z, 0..11) - 10.).abs() < 1.0e-10);
        }
        let left = flux(3, 0..5);
        for z in 3..12 {
            assert_eq!(v[z * 11 + 5], [0.; 2]);
            assert!((flux(z, 0..5) - left).abs() < 1.0e-10);
        }
        (left, v[2 * 11 + 4][0], v[2 * 11 + 6][0])
    };
    let (equal, u, w) = split(&depth);
    assert!((equal - 5.).abs() < 1.0e-9);
    assert!(u < 0. && w > 0.);
    for j in 8..11 {
        depth[11 * j..11 * j + 2].fill(0.);
        depth[11 * j + 2..11 * j + 5].fill(0.25);
    }
    let (left, diversion, _) = split(&depth);
    assert!(diversion > u);
    assert!(left > 0. && left < 3., "left arm {left}");
}

#[test]
fn the_inside_of_a_bend_is_still_and_the_outer_flow_turns() {
    let depth = [
        1., 1., 0., 0., 0., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 0., 0., 0., 1., 1., 1., 0., 0.,
        1., 1., 0., 0., 0., 1., 1.,
    ];
    let v = survey_current([5, 6], 1., &depth, 2.).unwrap();
    // Two rows carry all the discharge sideways at the neck.
    assert!((v[7][0] + v[12][0] - 2.).abs() < 1.0e-10);
    assert_eq!(v[20], [0., 0.]);
}

#[test]
fn reject_blockages_including_diagonal_contacts_but_allow_a_still_pool() {
    let dry = [1., 0., 0., 1.];
    assert!(survey_current([2, 2], 1., &dry, 1.).is_err());
    assert_eq!(survey_current([2, 2], 1., &dry, 0.).unwrap(), [[0.; 2]; 4]);
    assert!(survey_current([1, 1], 1., &[0.], -1.).is_err());
    assert!(survey_current([1, 1], 0., &[1.], 1.).is_err());
    assert!(survey_current([1, 1], 1., &[-1.], 1.).is_err());
    assert!(survey_current([1, 1], 1., &[f64::NAN], 1.).is_err());
    assert!(survey_current([1, 1], 1., &[1.], f64::INFINITY).is_err());
    assert!(survey_current([usize::MAX, 2], 1., &dry, 1.).is_err());
    assert!(survey_current([1, 1], 1., &dry, 1.).is_err());
}
