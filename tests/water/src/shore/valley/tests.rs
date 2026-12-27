use super::super::{Site, bed};
use super::*;
#[test]
fn valley_replay_has_identical_wet_support_and_flux_in_each_arm() {
    for reach in [Reach::Bend, Reach::Gorge] {
        let site = Site::Valley(reach);
        let (map, rating) = bed::prepare(site, None).expect("live");
        assert!(rating.is_none());
        let land = map.bed();
        let (_, dx, size) = land.lattice();
        assert_eq!(size, [261, 461]);
        let survey = &map.river(0).expect("registered current").charts[0].samples[0];
        if reach == Reach::Gorge {
            // Trace the current through a real dry gap and back into
            // one channel. A decorative rock cannot split the flux.
            for (z, expected) in [(1., 1), (8.5, 2), (14., 1)] {
                let (j, row) = land
                    .heights()
                    .chunks_exact(size[0])
                    .enumerate()
                    .find(|(j, _)| (land.point(j * size[0])[1] - z).abs() < 0.5 * dx)
                    .expect("survey station");
                let start = j * size[0];
                let mut channels = Vec::new();
                let mut dry = true;
                for (i, &elevation) in row.iter().enumerate() {
                    let k = start + i;
                    let depth = survey.levels[k] - elevation;
                    if depth > 0. {
                        if dry {
                            channels.push(0.);
                        }
                        *channels.last_mut().expect("wet section") +=
                            depth * survey.currents[k][1] * dx;
                    }
                    dry = depth <= 0.;
                }
                channels.retain(|v| *v > 0.01 * reach.discharge());
                eprintln!("Gorge z={z} m arm discharges {channels:?} m³/s");
                assert_eq!(channels.len(), expected, "at {z} m, {channels:?}");
                assert!(
                    channels.iter().all(|v| *v > 0.15 * reach.discharge()),
                    "at {z} m, {channels:?}"
                );
            }
        }
        let mut slow = f64::INFINITY;
        let mut fast = 0.0_f64;
        for (j, h) in land.heights().chunks_exact(size[0]).enumerate() {
            let a = j * size[0];
            if land.point(a)[1].abs() > 99. {
                continue;
            }
            let mut flux = 0.;
            for (i, &elevation) in h.iter().enumerate() {
                let k = a + i;
                let depth = (survey.levels[k] - elevation).max(0.);
                let [u, v] = survey.currents[k];
                flux += dx * v * depth;
                if depth > 0.5 {
                    assert!(survey.gains[k].iter().all(|g| *g > 0.));
                    slow = slow.min(u.hypot(v));
                    fast = fast.max(u.hypot(v));
                }
            }
            assert!(
                (flux - reach.discharge()).abs() < 1.0e-9,
                "{reach:?} row {j} volume {flux}"
            );
        }
        assert!(
            fast > 2. * slow && fast < 12.,
            "{reach:?} min {slow} max {fast}"
        );
        let mut counts = vec![];
        let gauge = map.river(0).expect("two stations");
        assert_eq!(gauge.gauges, vec![0., RISE]);
        let raised = &gauge.charts[0].samples[1];
        assert!(discharge(land, reach, RISE) > reach.discharge());
        assert!(gauge.charts[0].wetting[0].iter().any(Option::is_some));
        for j in 0..size[1] {
            let a = j * size[0];
            if land.point(a)[1].abs() > 99. {
                continue;
            }
            let rate = (a..a + size[0])
                .map(|k| {
                    dx * raised.currents[k][1] * (raised.levels[k] - land.heights()[k]).max(0.)
                })
                .sum::<f64>();
            assert!((rate - discharge(land, reach, RISE)).abs() < 1.0e-9);
        }
        let span = |m: &Map| {
            let [a, b] = m.surface_bounds(0).expect("mesh coverage");
            b[0] - a[0]
        };
        for (bands, wide) in [
            (Bands::Live, true),
            (Bands::Zero, false),
            (Bands::Current, false),
        ] {
            let mut variant = channel(
                reach,
                land.clone(),
                map.body(0).expect("reach").clone(),
                Profile {
                    margin_height: 0.52,
                    swash_ratio: 0.62,
                },
                bands,
                wide,
            )
            .expect("matched reach");
            variant.set_forcing(&bed::forcing(site)).expect("wind");
            let BodyKind::Chart(rounded) = &variant.body(0).expect("body").kind else {
                panic!("missing chart")
            };
            if wide {
                assert!(span(&variant) > 2.0 * span(&map));
            }
            counts.push(rounded.footprint.iter().filter(|v| **v).count());
            assert_eq!(survey.levels, rounded.levels);
            assert_eq!(survey.currents, rounded.currents);
            assert_eq!(variant.river(0).is_some(), bands != Bands::Current);
            if bands == Bands::Zero {
                let s = &variant.river(0).expect("registered").charts[0].samples[0];
                assert!(s.gains.iter().flatten().all(|v| v.to_bits() == 0));
            }
            for i in 0..land.heights().len() {
                let p = land.point(i);
                assert_eq!(
                    map.wet_sample(p).is_some(),
                    variant.wet_sample(p).is_some(),
                    "{p:?}"
                );
            }
            if wide {
                let mut reference = map.clone();
                for h in [RISE * 0.43, RISE, 0.] {
                    reference.set_gauge(0, h).expect("raise");
                    variant.set_gauge(0, h).expect("wide");
                    for i in 0..land.heights().len() {
                        let p = land.point(i);
                        assert_eq!(reference.wet_sample(p), variant.wet_sample(p), "{h} {p:?}");
                    }
                }
            }
        }
        assert!(counts[0] > counts[1] * 3);
        assert_eq!(counts[1], counts[2]);
    }
}
