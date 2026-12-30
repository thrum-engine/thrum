//! Upload budgets on a validation device and camera-free Metal readings of the same map.
use crate::probe_support;
use probe_support as support;

#[test]
fn continuous_map_matches_the_cpu_at_scattered_points_and_shores_and_stage_ramp() {
    let Some(test_gpu) = thrum_test_support::open(
        "continuous_map_matches_the_cpu_at_scattered_points_and_shores_and_stage_ramp",
        Some(wgpu::Backend::Metal),
        thrum_test_support::Profile::Portable,
        &thrum_test_support::Restriction::default(),
    ) else {
        return;
    };
    let map = support::fixture();
    let mut state = 0x1234_5678u32;
    let mut uniform = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / 16_777_216.0
    };
    let mut points: Vec<_> = (0..4096)
        .map(|_| [uniform() * 82.0 - 3.0, uniform() * 73.0 - 3.0])
        .collect();
    // Independently bracket the changes in still-water owner along transects,
    // then probe either side of every crossing at sub-cell spacing.
    let owner = |p: [f32; 2]| {
        map.sample(p.map(f64::from))
            .filter(|a| a.depth > 0.0)
            .map(|a| a.body)
    };
    let mut crossings = [0; 4];
    for j in 0_i16..134 {
        let z = f32::from(j) * 0.5 + 0.173;
        let mut previous = [-1.0, z];
        for i in 0_i16..155 {
            let point = [f32::from(i) * 0.5 + 0.037, z];
            if owner(previous) != owner(point) {
                let [mut lo, mut hi] = [previous[0], point[0]];
                let before = owner(previous);
                for id in [before, owner(point)].into_iter().flatten() {
                    crossings[id] += 1;
                }
                for _ in 0..16 {
                    let mid = lo.midpoint(hi);
                    if owner([mid, z]) == before {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                for delta in [-0.09, -0.01, -0.001, 0.001, 0.01, 0.09] {
                    points.push([lo.midpoint(hi) + delta, z]);
                }
            }
            previous = point;
        }
    }
    assert!(crossings.iter().all(|&n| n >= 10), "{crossings:?}");
    let input: Vec<_> = points
        .iter()
        .map(|&[x, z]| [x, z, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0])
        .collect();
    let mut seen = [0; 5];
    for (p, [answer, detail, _]) in points
        .into_iter()
        .zip(support::probe(&test_gpu, &map, &input))
    {
        let world = p.map(f64::from);
        let expected = map.sample(world);
        let body = expected.map_or(-1.0, |a| a.body as f32);
        assert_eq!(answer[0], body, "ownership at {p:?}");
        let bed = map.bed().height(world);
        seen[expected.map_or(4, |a| a.body)] += 1;
        assert_eq!(detail[2] != 0.0, bed.is_some());
        if let Some(bed) = bed {
            assert!((f64::from(answer[2]) - bed).abs() < support::EPS_METRES);
        }
        if let Some(expected) = expected {
            assert!((f64::from(answer[1]) - expected.row.level).abs() < support::EPS_METRES);
            if bed.is_some() {
                assert!((f64::from(answer[3]) - expected.depth).abs() < support::EPS_METRES);
            } else {
                assert!(answer[3] > 1e29);
            }
            for (actual, current) in detail.into_iter().zip(expected.row.current) {
                assert!(
                    (f64::from(actual) - current).abs() < support::EPS_CURRENT,
                    "{p:?}"
                );
            }
        }
    }
    assert!(seen.iter().all(|&n| n > 100), "{seen:?}");
    stage_ramp(&test_gpu);
    lake_slots(&test_gpu);
}

fn connected_bed() -> thrum_water_model::Map {
    use thrum_water_model::{Bed, BodyKind, Chart, End, Map, Profile, Stage};
    let mut lake = support::body("lake", BodyKind::Basin { seed: [14.0, 12.0] }, 5.0, 100.0);
    lake.stage = Stage {
        min: -1.0,
        max: 1.0,
        value: -1.0,
    };
    let sea = support::body("sea", BodyKind::Sea, 0.0, 1e5);
    let mut heights = vec![];
    let mut levels = vec![];
    let mut outlet = vec![];
    let mut pool = vec![];
    for z in 0..25 {
        for x in 0..61 {
            let channel = (20..=44).contains(&x) && (11..=13).contains(&z);
            let isolated = (30..=35).contains(&x) && (3..=6).contains(&z);
            let level = 4.0 - 0.25 * f64::from(x - 20);
            levels.push(level);
            outlet.push(channel);
            pool.push(isolated);
            heights.push(if channel {
                level - 2.0
            } else if isolated || x >= 45 {
                -4.0
            } else if (4..=19).contains(&x) && (6..=18).contains(&z) {
                (7.5 - 0.4 * f64::from(x)).max(2.0)
            } else {
                10.0
            });
        }
    }
    let chart = |name, levels, footprint, ends| {
        support::body(
            name,
            BodyKind::Chart(Chart {
                footprint,
                levels,
                ends,
                currents: vec![[0.1, 0.0]; 61 * 25],
            }),
            0.0,
            40.0,
        )
    };
    let exit = |body, x| End {
        body,
        segment: [[x, 11.0], [x, 13.0]],
        length: 5.0,
        mouth: body == 1,
    };
    Map::prepare(
        Bed::new([0.0; 2], 1.0, [61, 25], heights).expect("graded bed"),
        vec![
            lake,
            sea,
            chart("outlet", levels, outlet, vec![exit(0, 20.0), exit(1, 44.0)]),
            chart("pool", vec![0.0; 61 * 25], pool, vec![]),
        ],
        Profile {
            margin_height: 1.5,
            swash_ratio: 0.7,
        },
    )
    .expect("four connected and isolated water bodies")
}

fn stage_ramp(gpu: &thrum_test_support::Opened) {
    let mut map = connected_bed();
    let mut products =
        thrum_water::map_gpu::MapGpu::new(&gpu.device, &gpu.queue, &map).expect("GPU map");
    let points: Vec<_> = (0..16_u8)
        .map(|i| {
            [
                4.13 + 0.365 * f32::from(i),
                11.84,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            ]
        })
        .collect();
    let probes = support::Probe::new(&gpu.device, &products, &points);
    let mut wet = [0_u32; 16];
    let coverage = |m: &thrum_water_model::Map| {
        m.support_origins(0)
            .iter()
            .map(Option::is_some)
            .collect::<Vec<_>>()
    };
    let mut previous = coverage(&map);
    let mut bank_changes = 0;
    for tick in 1..=30 {
        let before = map.body(0).expect("prepared lake").stage.value;
        let target = f64::from(tick) / 15.0 - 1.0;
        map.set_stage(0, target).expect("stage ramp");
        for phase in 0..4 {
            let level = (target - before).mul_add(f64::from(phase) / 4.0, before);
            let display = map
                .display_stages(&[level, 0.0, 0.0, 0.0], &[])
                .expect("display interpolation");
            let layers = products
                .write_display(&gpu.queue, &display)
                .expect("upload");
            // The outlet carries changing levels. Both the lake and its
            // one-cell dry margin stay in the original surveyed layer.
            // Compare the entire lattice, independently of the upload bounds.
            let current = coverage(&display);
            let lake = u16::from(previous != current);
            let outlet = if phase == 0 { 0b0100 } else { 0 };
            assert_eq!(layers, outlet, "tick {tick}:{phase}");
            assert_eq!(products.lake_stage_upload_bytes(), 0, "tick {tick}:{phase}");
            bank_changes += lake;
            previous = current;
            for (i, (p, [answer, _, _])) in points.iter().zip(probes.read(gpu)).enumerate() {
                let expect = display.sample([p[0], p[1]].map(f64::from));
                assert_eq!(
                    answer[0],
                    expect.map_or(-1.0, |r| r.body as f32),
                    "{tick}:{phase} {i}"
                );
                if let Some(row) = expect {
                    assert!((f64::from(answer[1]) - row.row.level).abs() < support::EPS_METRES);
                    assert!((f64::from(answer[3]) - row.depth).abs() < support::EPS_METRES);
                    wet[i] += u32::from(row.depth > 0.0);
                }
            }
        }
    }
    assert!(
        (1..30).contains(&bank_changes),
        "{bank_changes} bank changes"
    );
    assert!(
        wet.iter().filter(|n| (1..120).contains(*n)).count() >= 10,
        "{wet:?}"
    );
}

// Opposite ends of the mask, a one-ULP saddle and two independent shores.
fn two_basins() -> thrum_water_model::Map {
    use thrum_water_model::{Bed, BodyKind, Chart, LakeCut, Map, Profile};
    let mut bed = Vec::new();
    let mut levels = Vec::new();
    let mut footprint = Vec::new();
    let mut cuts = Vec::new();
    for z in 0_i16..17 {
        for x in 0_i16..33 {
            let (middle, id) = if x <= 16 { (8, 1) } else { (24, 64) };
            let distance = (x - middle).abs().max((z - 8).abs());
            let ground = f32::from(distance) * 0.125 - 0.625;
            let inside = distance <= 6;
            bed.push(f64::from(ground));
            levels.push(-0.375);
            footprint.push(inside);
            cuts.push(LakeCut {
                id: if inside { id } else { 0 },
                sill: if x == 10 && z == 8 { -0.125 } else { ground },
                margin: ground - 0.125,
                river: if x == 6 && z == 8 {
                    -0.1875
                } else {
                    f32::NEG_INFINITY
                },
            });
        }
    }
    let chart = Chart {
        currents: vec![[0.; 2]; bed.len()],
        levels,
        footprint,
        ends: Vec::new(),
    };
    let mut map = Map::prepare(
        Bed::new([0., 0.], 1., [33, 17], bed).expect("surveyed bed"),
        vec![support::body("paired", BodyKind::Chart(chart), 0., 10.)],
        Profile {
            margin_height: 0.25,
            swash_ratio: 0.6,
        },
    )
    .expect("two basins");
    map.install_lakes(cuts).expect("lake cuts");
    map
}

#[test]
fn moving_either_lake_writes_no_survey_texels() {
    // Exercise the real map writer on CI as well as the sampling proof on Metal.
    let (device, queue) = thrum_test_support::device_without_gpu();
    let mut map = two_basins();
    let mut products = thrum_water::map_gpu::MapGpu::new(&device, &queue, &map).expect("GPU map");
    let surveyed = products.source(3);
    assert_ne!(surveyed, thrum_water::map_gpu::declarations());
    let mut stages = [0.; 64];
    for (slot, level) in [
        (0, -0.5),
        (63, -0.125),
        (0, -0.125),
        (0, (-0.125_f32).next_up()),
        (63, -0.25),
        (63, -0.5),
        (0, -0.5),
    ] {
        stages[slot] = level;
        map.set_lake_stages((1 << 63) | 1, stages)
            .expect("valid levels");
        assert_eq!(products.write_display(&queue, &map).expect("display"), 0);
        assert_eq!(products.lake_stage_upload_bytes(), 0);
    }
    assert_eq!(products.source(3), surveyed);
}

fn lake_slots(gpu: &thrum_test_support::Opened) {
    let mut map = two_basins();
    let mut products =
        thrum_water::map_gpu::MapGpu::new(&gpu.device, &gpu.queue, &map).expect("GPU map");
    let points: Vec<_> = (0..=208_i16)
        .map(|i| [3. + f32::from(i) / 8., 8., 0., 0., 0., 0., 0., 0.])
        .collect();
    let probes = support::Probe::new(&gpu.device, &products, &points);
    let mut worst = 0_f64;
    let mut count = 0;
    for (low, high) in [
        (-0.5, -0.125),
        (-0.125, -0.375),
        ((-0.125_f32).next_up(), -0.25),
        (-0.0625, -0.5),
    ] {
        let mut stages = [0.; 64];
        stages[0] = low;
        stages[63] = high;
        map.set_lake_stages((1 << 63) | 1, stages)
            .expect("valid levels");
        assert_eq!(
            products
                .write_display(&gpu.queue, &map)
                .expect("stage update"),
            0
        );
        assert_eq!(products.lake_stage_upload_bytes(), 0);
        for (p, [answer, _, _]) in points.iter().zip(probes.read(gpu)) {
            let expected = map.wet_sample([p[0], p[1]].map(f64::from));
            let wet = answer[0] >= 0. && answer[3] > 0.;
            assert_eq!(
                wet,
                expected.is_some(),
                "at {} with {low} {high} got {answer:?} vs {expected:?}",
                p[0]
            );
            if let Some(expected) = expected {
                count += 1;
                worst = worst.max((f64::from(answer[1]) - expected.row.level).abs());
            }
        }
    }
    assert!(count > 200);
    assert!(worst < support::EPS_METRES, "{worst}");
}
