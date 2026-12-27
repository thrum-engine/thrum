use super::survey_current;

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
