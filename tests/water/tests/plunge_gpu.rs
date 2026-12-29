//! Submitted plunge sources, foam and interaction waves.
#[cfg(target_os = "macos")]
use crate::support;

thrum_test_support::macos_gpu_test! {
fn a_falling_sheet_throws_water_over_the_moving_pool() {
    use support::{Fixture, fall};
    use thrum_scene_kit::sky::Camera;
    use thrum_render::synthetic::DisplayOverlay;

    let Some(gpu) = thrum_test_support::gpu("plunge return", Some(wgpu::Backend::Metal)) else {
        return;
    };
    // Across the pool, looking along the lip. The incoming sheet is
    // centred on z = 2 sqrt(6/g) at contact, near the middle of the frame.
    // Only the water sent back out by the pool can rise on the left.
    let camera = Camera::look_at([3.6, 0.85, 1.56], [0.0, 0.85, 1.56], 50.0);
    let fall::Scene { game, report, map, .. } = fall::scene(0.0, true, false, camera);
    let mut scene = Fixture::from_game(&gpu, [256, 144],
        game.with_display_overlay(DisplayOverlay::TemporalInputs), report);
    let mut samples = [[0usize; 4]; 3];
    // A horizontal launch from 3 m takes sqrt(6/g) = 46.9 ticks.
    // Close the gate before any water from the stronger pulse can land.
    for tick in 0..134 {
        if let Some(gauge) = match tick { 16 => Some(0.5), 56 => Some(1.0), 88 => Some(0.0), _ => None } {
            map.lock().unwrap().set_gauge(0, gauge).unwrap();
        }
        scene.frame_without_timings((fall::STEP * tick).as_secs_f64());
        let stage = match tick {
            2..=61 => 0,
            65..=92 => 1,
            106..=133 => 2,
            _ => continue,
        };
        let counts = &mut samples[stage];
        for (i,[reaction,depth,dx,dy]) in scene.witness().into_iter().enumerate() {
            if i%256 >= 103 || i/256 < 34 || i/256 >= 128 || reaction < 0.09 || dx.abs() > 36.0 || dy.abs() > 36.0 {
                continue;
            }
            counts[0] += usize::from(dy > 0.23);
            counts[1] += usize::from(dy < -0.23);
            counts[2] += usize::from(dx > 0.23);
            counts[3] += usize::from(dy > 0.23 && depth > 0.001);
        }
    }
    eprintln!("Spray pixels rising, falling, moving out, rising over the pool {samples:?}");
    assert_eq!(samples[0], [0; 4]);
    for i in 0..4 {
        assert!(samples[2][i] > 4 * samples[1][i] + 30, "{samples:?}");
    }
}
}

thrum_test_support::macos_gpu_test! {
fn running_lip_feeds_the_pool_and_the_dry_sample_feeds_nothing() {
    use support::fall;
    use thrum_scene_kit::sky::Camera;
    use thrum_water::interaction::Witness;

    let Some(gpu) = thrum_test_support::gpu("plunge stocks and rings", Some(wgpu::Backend::Metal)) else { return; };
    let camera = Camera::look_at([0.0, 7.4, 4.0], [0.0, 0.0, 3.0], 55.0);
    let fall::Scene { game, report, map, foam, wake, .. } = fall::scene(0.0, true, true, camera);
    let step = std::time::Duration::from_millis(50);
    let game = game.with_tick_duration(step).expect("compact transport clock");
    let mut scene = support::Fixture::from_game(&gpu, [20, 12], game, report);
    let foam = foam.expect("stocks");
    let wake = wake.expect("endpoints");
    // Start with the dry lip so its empty stocks and wake cannot contain water
    // from the running sample. Then open the gauge in the same prepared scene.
    let mut trial = |gauge, first_tick, last_tick| {
        map.lock().expect("map").set_gauge(0, gauge).expect("fall gauge");
        for tick in (first_tick..=last_tick).step_by(8) {
            scene.frame_without_timings((step * tick).as_secs_f64());
        }
        let sample = foam.latest().expect("foam submitted");
        let stocks = support::foam_stocks(&scene, &sample);
        let plane = sample.side as usize * sample.side as usize;
        let start = sample.banks[1] * 2 * plane;
        let [x0, z0] = sample.origins[1][0];
        let spacing = sample.spacing[0];
        let mut strongest = [0.0_f32; 3];
        for (i, q) in stocks[start..][..plane].iter().enumerate() {
            let x = x0 + (f32::from(u16::try_from(i % sample.side as usize).expect("column")) + 0.5) * spacing;
            let z = z0 + (f32::from(u16::try_from(i / sample.side as usize).expect("row")) + 0.5) * spacing;
            if x.abs() < 1.5 && (1.0..2.2).contains(&z) {
                strongest[0] = strongest[0].max(q[0]);
                strongest[1] = strongest[1].max(q[1]);
            }
            if x.abs() < 1.5 && (2.3..3.7).contains(&z) {
                strongest[2] = strongest[2].max(q[1] + q[2]);
            }
        }
        let wake = wake.latest().expect("interaction submitted");
        let state: Vec<[f32; 2]> = support::foam_buffer(&scene, &wake.buffer);
        let end = wake.endpoints[1];
        let [_, z0] = end.origins[0];
        let live = state[end.offsets[0]..][..Witness::SIDE * Witness::SIDE].iter().enumerate()
            .filter(|(i, value)| {
                let z = z0 + f32::from(u16::try_from(i / Witness::SIDE).expect("row")) * Witness::CELL_METRES[0];
                z > 2.2 && value[0].abs() > 1e-7
            }).count();
        assert_eq!(map.lock().expect("map").gauge(0).to_bits(), f64::to_bits(gauge));
        (strongest, live)
    };
    let (dry, dry_rings) = trial(0.0, 0, 24);
    let (in_flight, before_impact) = trial(1.0, 25, 33);
    assert_eq!(in_flight.map(f32::to_bits), [0; 3]);
    assert_eq!(before_impact, 0);
    let (running, rings) = trial(1.0, 41, 65);
    eprintln!("Metal plunge air, fresh film, carried film={running:?}; ring cells={rings}; dry={dry:?}/{dry_rings}");
    assert!(running[0] > 0.02 && running[1] > 0.02 && running[2] > 0.01 && rings > 20);
    assert_eq!(dry.map(f32::to_bits), [0; 3]);
    assert_eq!(dry_rings, 0);
}
}

thrum_test_support::macos_gpu_test! {
fn a_rising_stream_digs_and_returns_a_wave_across_the_pool() {
    use support::{Fixture, island};
    use thrum_water::interaction::Witness;
    use water_scene::{island::Wind, river};

    let Some(gpu) = thrum_test_support::gpu("spring rebound", Some(wgpu::Backend::Metal)) else {
        return;
    };
    island::with_cooked_island("plunge_gpu::a_rising_stream_digs_and_returns_a_wave_across_the_pool", || {
        let scratch = thrum_test_support::Scratch::new("spring-rebound");
        let run = river::build_fall(Wind::Trade, true, Some(scratch.path())).expect("spring");
        let wake = run.wake.expect("waves");
        let mut scene = Fixture::from_game(&gpu, [48, 27], run.game, run.report);
        scene.parameters(r#"{"camera.river":7,"spring.stage":0}"#);
        scene.warm_cooked_with_clock(|_| 0.0);

        // Drive the same pool through the dry, 3 m³/s and 10 m³/s gauges.
        // Read signed heights before shading. Count only water below the lip.
        let mut response = [[0.0_f32; 3]; 3];
        for tick in (0..=252).step_by(4) {
            match tick {
                16 => scene.parameters(r#"{"spring.stage":0.5}"#),
                80 => scene.parameters(r#"{"spring.stage":1}"#),
                _ => {}
            }
            scene.frame_without_timings(f64::from(tick) / 60.0);
            if tick == 0 || tick % 12 != 0 { continue; }
            let w = wake.latest().expect("interaction endpoint");
            let s = w.endpoints[1];
            let states: Vec<[f32; 2]> = support::foam_buffer(&scene, &w.buffer);
            let plane = &states[s.offsets[0]..][..Witness::SIDE * Witness::SIDE];
            let [x0, z0] = s.origins[0];
            let step = w.cell_metres[0];
            // The first measured pool contact is 0.72 s after release.
            // Keep the whole interval before that in the dry check.
            let [up, down, travel] = &mut response[usize::from(tick >= 59) + usize::from(tick >= 123)];
            for (i, &[h, _]) in plane.iter().enumerate() {
                let x = f32::from(u16::try_from(i % Witness::SIDE).expect("column")) * step + x0;
                let z = f32::from(u16::try_from(i / Witness::SIDE).expect("row")) * step + z0;
                if !(174.0..186.0).contains(&x) { continue; }
                assert!(h.is_finite());
                if (-25.0..-22.0).contains(&z) {
                    *up = up.max(h);
                    *down = down.max(-h);
                } else if (-21.0..-18.0).contains(&z) {
                    *travel = travel.max(h.abs());
                }
            }
        }
        let [dry, medium, full] = response;
        eprintln!("Spring crests, troughs, downstream heights in metres {response:?}");
        assert_eq!(dry.map(f32::to_bits), [0; 3]);
        for i in [0, 1] {
            assert!(medium[i] > 0.065 && full[i] > 1.3 * medium[i], "{response:?}");
            assert!(full[i] < 0.85, "{response:?}");
        }
        assert!(full[2] > 0.055 && full[2] < full[0].max(full[1]), "{response:?}");
    });
}
}

thrum_test_support::macos_gpu_test! {
fn a_running_fall_opens_with_foam_carried_down_the_receiving_stream() {
    use support::fall;
    use thrum_scene_kit::sky::Camera;

    let Some(gpu) = thrum_test_support::gpu("running plunge", Some(wgpu::Backend::Metal)) else {
        return;
    };
    let camera = Camera::look_at([0.0, 7.4, 4.0], [0.0, 0.0, 3.0], 55.0);
    let fall::Scene { game, report, foam, .. } = fall::scene(1.0, true, true, camera);
    let mut scene = support::Fixture::from_game(&gpu, [20, 12], game, report);
    let foam = foam.expect("stocks");
    scene.frame_without_timings(0.);
    let opening = foam.latest().expect("opening pool");
    assert_eq!(opening.report.ticks, [0; 2]);
    let cells = support::foam_stocks(&scene, &opening);
    // A held tick after a camera cut must neither clear nor add to
    // either bank. There is still no elapsed simulation time.
    scene.host.invalidate_history();
    scene.frame_without_timings(0.);
    let held = foam.latest().expect("held pool");
    assert_eq!(held.report.resets, opening.report.resets);
    let unchanged = support::foam_stocks(&scene, &held);
    assert_eq!(cells.len(), unchanged.len());
    assert!(cells.iter().zip(unchanged).all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits)));
    let plane = (opening.side * opening.side) as usize;
    for (level, spacing) in opening.spacing.into_iter().enumerate() {
        let start = (opening.banks[1] * 2 + level) * plane;
        let [x0, z0] = opening.origins[1][level];
        let mut air = 0.0_f32;
        let mut film = 0.0_f32;
        let mut carried = 0.0_f32;
        let mut against = 0.0_f32;
        for (i, &q) in cells[start..][..plane].iter().enumerate() {
            if q.map(f32::to_bits) == [0; 4] { continue; }
            let x = x0 + (f32::from(u16::try_from(i % opening.side as usize).unwrap()) + 0.5) * spacing;
            let z = z0 + (f32::from(u16::try_from(i / opening.side as usize).unwrap()) + 0.5) * spacing;
            assert!(q.into_iter().all(|v| (0.0..=1.0).contains(&v)) && q[1] + q[2] <= 1.00001);
            // The higher stream and the dry cliff face have no arrivals.
            assert!(z >= -0.5 && x.abs() < 5.5 && z < 10.5, "unexpected film at {x}, {z}");
            if x.abs() < 1.5 {
                // A 2 m/s launch from 3 m hits at z = 1.56 m. The
                // receiving current runs towards increasing z at 0.8 m/s.
                if (1.0..2.2).contains(&z) {
                    air = air.max(q[0]);
                    film = film.max(q[1]);
                } else if (2.5..3.5).contains(&z) {
                    carried = carried.max(q[1] + q[2]);
                } else if z < 0.6 {
                    against = against.max(q[1] + q[2]);
                }
            }
        }
        eprintln!("opening {spacing} m cells: air {air}, film {film}, downstream {carried}, upstream {against}");
        assert!(air > 0.005 && film > 0.02);
        assert!(carried > 0.02 && carried > 2. * against);
    }
}
}
