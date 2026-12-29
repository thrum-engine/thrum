//! Submitted depth and continuous level proofs for the selected rain yard.
#[cfg(target_os = "macos")]
use crate::support;

thrum_test_support::macos_gpu_test! {
fn submitted_yard_depth_matches_the_hollows_map() {
    let Some(gpu) = thrum_test_support::gpu(
        "submitted_yard_depth_matches_the_hollows_map",
        Some(wgpu::Backend::Metal),
    ) else {
        return;
    };
    support::island::with_cooked_island("puddles_gpu::submitted_yard_depth_matches_the_hollows_map", || {
        check_yard_depth(&gpu);
        check_yard_transitions(&gpu);
    });
}
}

thrum_test_support::macos_gpu_test! {
fn a_small_strike_throws_drops_without_a_foam_field() {
    use support::{Fixture, island};
    use water_scene::island::{Wind, build_rain_all};
    let Some(gpu) = thrum_test_support::gpu("yard spray", Some(wgpu::Backend::Metal)) else {
        return;
    };
    island::with_cooked_island("puddles_gpu::a_small_strike_throws_drops_without_a_foam_field", || {
        let (game, report, _, _) = build_rain_all(Wind::Calm, true).expect("rain yard");
        let mut scene = Fixture::from_game(&gpu, [480,270], game, report);
        scene.parameters(r#"{"camera.island":19,"rain.rate":95,"rain.time_scale":600,"sun.elevation":24,"sun.azimuth":62}"#);
        scene.warm_cooked_with_clock(|_| 0.0);
        let advance = |scene: &mut Fixture, tick: u32| {
            scene.frame_without_timings(f64::from(tick)*0.016_666_667);
        };
        for tick in (6..=120).step_by(6) { advance(&mut scene,tick); }
        scene.parameters(r#"{"rain.rate":0,"rain.time_scale":1}"#);
        for tick in (126..=156).step_by(6) { advance(&mut scene,tick); }
        let clear = scene.host.capture_pixels().expect("quiet yard");
        scene.parameters(r#"{"rain.stone_left":1}"#);
        for tick in (158..=166).step_by(2) { advance(&mut scene,tick); }
        let splash = scene.host.capture_pixels().expect("rising spray");
        for tick in (172..=238).step_by(6) { advance(&mut scene,tick); }
        let after = scene.host.capture_pixels().expect("settled spray");
        assert!(scene.report.lock().expect("report").foam.is_none());
        // Against the stationary post and wall, well clear of the surface.
        // Count moving highlights and check that none hang in the air.
        let glints = |frame:&[u8]| {
            let mut count=0;
            for y in 20..115 {
                for x in 263..455 {
                    let i=4*(y*480+x);
                    if frame[i+1].saturating_sub(clear[i+1])>25 {
                        count+=1;
                    }
                }
            }
            count
        };
        let rising=glints(&splash);
        let settled=glints(&after);
        eprintln!("Metal puddle highlights at launch {rising}, remaining {settled}");
        assert!(rising>26 && settled*6<rising, "visible drops {rising}, remaining {settled}");
    });
}
}

thrum_test_support::macos_gpu_test! {
fn crossing_impulses_lift_and_light_both_sides_of_the_post() {
    use support::{Fixture, island};
    use water_scene::island::{Wind, build_rain_all};
    let Some(gpu) = thrum_test_support::gpu("yard rings", Some(wgpu::Backend::Metal)) else {
        return;
    };
    island::with_cooked_island("puddles_gpu::crossing_impulses_lift_and_light_both_sides_of_the_post", || {
        let (game, report, _, _) = build_rain_all(Wind::Calm, true).expect("rain yard");
        let mut scene = Fixture::from_game(&gpu, [320,180], game, report);
        scene.parameters(r#"{"camera.island":9,"rain.rate":95,"rain.time_scale":600,"sun.elevation":24,"sun.azimuth":62}"#);
        scene.warm_cooked_with_clock(|_| 0.0);
        let advance = |scene: &mut Fixture, tick: u32| {
            scene.frame_without_timings(f64::from(tick)*0.016_666_667);
        };
        for tick in (6..=120).step_by(6) { advance(&mut scene,tick); }
        scene.parameters(r#"{"rain.rate":0,"rain.time_scale":1}"#);
        for tick in (126..=156).step_by(6) { advance(&mut scene,tick); }
        let flat = scene.witness();
        let still = scene.host.capture_pixels().expect("quiet tile");
        scene.parameters(r#"{"rain.stone_left":1}"#);
        for tick in (158..=172).step_by(2) { advance(&mut scene,tick); }
        scene.parameters(r#"{"rain.stone_sill":1}"#);
        for tick in (174..=218).step_by(2) { advance(&mut scene,tick); }
        let waves = scene.witness();
        let light = scene.host.capture_pixels().expect("crossing rings");
        // Look outboard of each impact, clear of the post, marker and
        // airborne spray. Both reflected light and the surface must move.
        for span in [133..154, 230..249] {
            let mut up = 0;
            let mut down = 0;
            let mut seen = 0;
            for x in span {
                for y in 73..100 {
                    let i = y * 320 + x;
                    let change = waves[i][1] - flat[i][1];
                    up += usize::from(change > 1e-6);
                    down += usize::from(change < -1e-6);
                    let difference: u32 = (0..3).map(|c| u32::from(light[4*i+c].abs_diff(still[4*i+c]))).sum();
                    seen += usize::from(difference >= 18);
                }
            }
            assert!(up+down > 45 && seen > 25,
                "ring lost its relief or its light, {up} up, {down} down, {seen} visible");
        }
    });
}
}

#[cfg(target_os = "macos")]
fn check_yard_transitions(gpu: &thrum_test_support::Gpu) {
    use std::{collections::BTreeMap, time::Duration};
    use thrum_app::Game;
    use water_scene::island::{Wind, build_rain_yard_levels};
    const EXTENT: [u32; 2] = [96, 64];
    const POINTS: [[f32; 2]; 5] = [
        [147.575, 66.225],
        [152.4, 65.0],
        [151.75, 67.8],
        [147.2, 66.2],
        [149.75, 66.35],
    ];
    let (game, report, map, replies) = build_rain_yard_levels(Wind::Calm, true).expect("rain yard");
    let mut scene = support::Fixture::from_game(gpu, EXTENT, game, report);
    scene.parameters(r#"{"camera.island":3,"rain.rate":0}"#);
    scene.warm_cooked();
    let frame_time = |tick: u32| (Duration::from_nanos(16_666_667) * tick).as_secs_f64();
    scene.frame_without_timings(frame_time(60));
    scene.frame_without_timings(frame_time(61));
    scene.finish_tick_queries();
    let creations = scene.host.pipeline_creation_count();
    let report = scene.report.lock().expect("water report");
    let storage = report.resources.clone();
    assert_eq!(
        report.hollow_surface_vertices, 0,
        "dry yard submits no tile"
    );
    drop(report);
    let identity = map.lock().expect("yard map").generation(3);
    let float_line = |scene: &mut support::Fixture| {
        scene.game.poll_status();
        let controls: serde_json::Value =
            serde_json::from_str(&scene.game.controls_mut().describe_json())
                .expect("control description");
        controls["controls"]
            .as_array()
            .expect("controls array")
            .iter()
            .find(|item| item["key"] == "rain.float_level")
            .expect("float readout")["value"]
            .as_f64()
            .expect("float level in metres")
    };
    let mut previous = float_line(&mut scene);
    let floor = previous;
    let mut history = BTreeMap::new();
    let mut first_tiles = None;
    let mut greatest_tiles = 0;
    let mut last_reply = 0;
    let mut matched_replies = 0;
    let mut state = 0;
    scene.parameters(r#"{"rain.rate":100,"rain.time_scale":600}"#);
    for tick in 62..=270 {
        let sample = scene.frame_without_timings(frame_time(tick));
        assert_eq!(sample.completed_ticks, 1);
        let published = map.lock().expect("yard map");
        history.insert(
            sample.tick,
            POINTS.map(|position| {
                published
                    .sample(position.map(f64::from))
                    .filter(|hit| hit.depth > 0.0)
                    .map(|hit| hit.row.level)
            }),
        );
        drop(published);
        let vertices = scene
            .report
            .lock()
            .expect("water report")
            .hollow_surface_vertices;
        if vertices > 0 {
            first_tiles.get_or_insert(vertices);
            greatest_tiles = greatest_tiles.max(vertices);
        }
        scene.finish_tick_queries();
        let line = float_line(&mut scene);
        assert!(
            (line - previous).abs() < 0.015,
            "the float stepped at {tick}"
        );
        previous = line;
        let reply = replies.lock().expect("yard query reply").clone();
        let Some(reply) = reply.filter(|reply| reply.posted > last_reply && !reply.held) else {
            continue;
        };
        last_reply = reply.posted;
        let Some(authoritative) = history.get(&reply.posted) else {
            continue;
        };
        assert_eq!(reply.points.len(), POINTS.len());
        let mut levels = [None; 5];
        for (answer, (position, &expected)) in reply
            .points
            .iter()
            .zip(POINTS.into_iter().zip(authoritative))
        {
            assert_eq!(
                answer.point.position.map(f32::to_bits),
                position.map(f32::to_bits)
            );
            assert_eq!(answer.point.use_tick, reply.posted);
            assert!(
                answer.bed.is_some(),
                "the query retains local bed on dry ground"
            );
            assert_eq!(
                answer.surface.wet,
                expected.is_some(),
                "point {} in reply {}",
                answer.index,
                reply.posted
            );
            if let Some(height) = expected {
                assert_eq!(answer.surface.body, Some(3));
                let actual = answer.surface.sample.height;
                assert!(
                    (actual - height).abs() < 0.000_04,
                    "stale query at {}: {actual} vs {height}",
                    reply.posted
                );
                levels[answer.index] = Some(actual);
            }
        }
        matched_replies += 1;
        assert!(
            levels[1].is_none() && levels[2].is_none(),
            "beside the float and under the roof answer dry"
        );
        if let Some(height) = levels[0] {
            assert!(
                (line - height.max(floor)).abs() < 0.000_11,
                "float consumes the query height"
            );
        }
        if let [Some(low), Some(high)] = [levels[3], levels[4]] {
            let joined = low.to_bits() == high.to_bits();
            if !joined && state == 0 {
                state = 1;
            } else if joined && state == 1 && line > floor + 0.0001 {
                state = 2;
                assert!(
                    scene
                        .witness()
                        .iter()
                        .all(|pixel| pixel[2].abs() < 65_000.0),
                    "merge reset history"
                );
                scene.parameters(r#"{"rain.rate":0,"rain.drying":100}"#);
            } else if !joined && state == 2 {
                state = 3;
                assert!(
                    scene
                        .witness()
                        .iter()
                        .all(|pixel| pixel[2].abs() < 65_000.0),
                    "parting reset history"
                );
                break;
            }
        }
    }
    assert_eq!(state, 3, "GPU replies followed the merge and parting");
    assert!(matched_replies > 30);
    let first_tiles = first_tiles.expect("sparse fill submits tiles");
    assert!(first_tiles < greatest_tiles && greatest_tiles < 128_000);
    eprintln!(
        "Metal matched {matched_replies} body-query replies, dry/sparse/wet vertices 0/{first_tiles}/{greatest_tiles}"
    );
    assert_eq!(scene.host.pipeline_creation_count(), creations);
    assert_eq!(
        scene.report.lock().expect("water report").resources,
        storage
    );
    let published = map.lock().expect("yard map");
    assert_eq!(published.generation(3), identity);
    assert_eq!(published.held_level_tables, 0);
}

#[cfg(target_os = "macos")]
fn check_yard_depth(gpu: &thrum_test_support::Gpu) {
    use support::depth::DepthTap;
    use thrum_scene_kit::sky::{Camera, ContentStatus};
    use thrum_water_model::Map;
    use water_scene::island::{Wind, build_rain_yard_cost};

    const EXTENT: [u32; 2] = [320, 200];
    const EPS_METRES: f64 = 0.000_04;
    const YARD_BODY: usize = 3;
    const RAIN: &str = r#"{"camera.island":3,"rain.rate":100,"rain.time_scale":600}"#;
    let camera = Camera::look_at([149.0, 33.12, 64.94], [149.0, 18.12, 65.0], 45.0);
    let matrix = support::depth::matrix(camera, EXTENT);
    let make = |draw_water| {
        // Both arms use the same opaque ground. The moving float has its own
        // query check and would otherwise contribute a different opaque depth.
        let (game, report, map, _) =
            build_rain_yard_cost(Wind::Calm, draw_water).expect("rain yard");
        let tap = DepthTap::default();
        let game = game.with_contribution(Box::new(tap.contribution(EXTENT)), || {
            ContentStatus::Drawn(1)
        });
        let mut scene = support::Fixture::from_game(gpu, EXTENT, game, report);
        scene.parameters(r#"{"camera.island":3,"rain.rate":0}"#);
        scene.warm_cooked();
        scene.frame(1.0);
        scene.parameters(RAIN);
        (scene, tap, map)
    };
    let (mut wet, depth, map) = make(true);
    let (mut opaque, opaque_depth, _) = make(false);
    let mut split = false;
    let mut joined = false;
    for time in [1.25, 2.0] {
        wet.frame(time);
        opaque.frame(time);
        let surface = depth.read(&wet);
        let floor = opaque_depth.read(&opaque);
        let map = map.lock().expect("yard map");
        let owner = |map: &Map, point| {
            map.sample(point)
                .filter(|s| s.body == YARD_BODY && s.depth > 0.0)
        };
        let pits = [[147.2, 66.2], [149.75, 66.35]];
        if let [Some(a), Some(b)] = pits.map(|point| owner(&map, point)) {
            split |= a.row.level.to_bits() != b.row.level.to_bits();
            joined |= a.row.level.to_bits() == b.row.level.to_bits();
        }
        let mut checked_water = 0;
        let mut checked_dry = 0;
        let mut maximum_error = 0.0_f64;
        for y in 0..EXTENT[1] {
            for x in 0..EXTENT[0] {
                let index = (y * EXTENT[0] + x) as usize;
                if floor[index] == 0.0 {
                    continue;
                }
                let point = support::world_at(matrix, EXTENT, [x, y], floor[index]);
                let [x_world, z_world] = [f64::from(point.x), f64::from(point.z)];
                if !(144.0..154.0).contains(&x_world) || !(61.0..69.0).contains(&z_world) {
                    continue;
                }
                let expected = owner(&map, [x_world, z_world]);
                let is_wet = expected.is_some();
                // The CPU label is a cell-centre test. Ground clips the
                // surface continuously at the edge of the same cells.
                if [-0.05, 0.0, 0.05].into_iter().any(|dx| {
                    [-0.05, 0.0, 0.05]
                        .into_iter()
                        .any(|dz| owner(&map, [x_world + dx, z_world + dz]).is_some() != is_wet)
                }) {
                    continue;
                }
                let expect_visible_water =
                    expected.filter(|hit| f64::from(point.y) < hit.row.level);
                if let Some(hit) = expect_visible_water {
                    assert!(
                        surface[index] > floor[index],
                        "missing water at {point:?} at {time}"
                    );
                    let submitted = support::world_at(matrix, EXTENT, [x, y], surface[index]);
                    let error = (f64::from(submitted.y) - hit.row.level).abs();
                    maximum_error = maximum_error.max(error);
                    assert!(
                        error <= EPS_METRES,
                        "sloping surface at {submitted:?} vs {}",
                        hit.row.level
                    );
                    checked_water += 1;
                } else {
                    assert_eq!(
                        surface[index].to_bits(),
                        floor[index].to_bits(),
                        "unexpected puddle at {point:?}"
                    );
                    checked_dry += 1;
                }
            }
        }
        assert!(checked_water > 100 && checked_dry > 100);
        assert!(owner(&map, [151.75, 67.8]).is_none(), "under the roof");
        assert!(
            owner(&map, [152.4, 65.0]).is_none(),
            "beside the paving puddle"
        );
        eprintln!(
            "Metal yard at {time:.2}s: {checked_water} wet, {checked_dry} dry; maximum level error {maximum_error:.8} m"
        );
    }
    assert!(split && joined, "samples must straddle the paving merge");
}
