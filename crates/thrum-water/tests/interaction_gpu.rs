//! Submitted Metal interaction endpoints and the public body query.
use crate::interaction_fixture;
mod source_sum;
mod underway;

use interaction_fixture::{Fixture, TERRAIN_WIDTH, current, shore, terrain};
use thrum_water::{
    interaction::{BodyPressure, Limits, Witness},
    query::{BodyQuery, QueryPoint},
};
use thrum_water_model::Impulse;

fn pressure(id: u32, place: [f64; 2], heading: f64) -> BodyPressure {
    BodyPressure {
        id,
        place,
        heading,
        footprint: [1.45, 0.58],
        force: 36_000.0,
    }
}

fn impact(tick: u64, id: u64, x: f64, vertical: f64) -> Impulse {
    Impulse {
        id,
        place: [x, 0.0],
        vertical,
        radius: 0.45,
        tick,
    }
}

#[test]
fn a_hitch_keeps_each_strikes_age_in_the_lake() {
    let Some(mut f) = Fixture::with_focus(
        terrain(|_| -2.0),
        Some(Limits::default()),
        None,
        false,
        Some([0.; 2]),
    ) else {
        return;
    };
    let mut run = |stride: usize| {
        f.timeline(u64::try_from(stride).expect("tick stride"));
        f.draw(0);
        // Include the leading and trailing edges and a pair within the
        // same two-tick display interval.
        for (tick, x, impulse) in [(1, -0.5, 6.), (5, 0., 4.), (6, 0.4, 3.), (8, 1., 2.)] {
            f.mailbox().post_impulse(Impulse {
                radius: 0.08,
                ..impact(tick, tick, x, impulse)
            });
        }
        for tick in (stride..=8).step_by(stride) {
            f.draw(u64::try_from(tick).expect("tick"));
        }
        f.read()
    };
    let reference = run(1);
    let mut worst = 0_f64;
    for stride in [2, 4, 8] {
        let other = run(stride);
        for channel in 0..2 {
            let mut reference_energy = 0.;
            let mut residual = 0.;
            for (p, q) in reference.level(0).iter().zip(other.level(0)) {
                reference_energy += f64::from(p[channel]).powi(2);
                residual += f64::from(p[channel] - q[channel]).powi(2);
            }
            let error = (residual / reference_energy).sqrt();
            eprintln!("stride {stride}, channel {channel}, relative error {error:.6}");
            assert!(error.is_finite());
            worst = worst.max(error);
        }
    }
    assert!(worst < 0.02);
}

#[test]
fn a_floating_hull_radiates_its_changing_reaction_without_a_height_jump() {
    use thrum_water::interaction::Waterplane;

    let Some(mut f) = Fixture::new(terrain(|_| -3.), Limits::default()) else {
        return;
    };
    let points = [[0., 0.], [1.35, 0.2], [1.75, 0.7], [-0.5, -1.]];
    let mut run = |timeline, weight, split: bool| {
        f.timeline(timeline);
        let mut start = 0.;
        let mut end = [0.; 4];
        for tick in 0..=8 {
            let force = weight + if (1..=4).contains(&tick) { 12_000. } else { 0. };
            let plane = Waterplane {
                id: 8,
                place: [0.; 2],
                heading: 0.31,
                half_extent: [1.5, 0.7],
                spread: 0.4,
                force,
            };
            if timeline <= 2 {
                f.mailbox().post_loads(tick, Some(8), Vec::new(), &[plane]);
            } else {
                f.mailbox()
                    .post_hulls(tick, Some(8), Vec::new(), [(plane, weight)]);
            }
            if split || tick == 0 || tick == 8 {
                f.draw(tick);
            }
            if split && tick == 1 {
                start = f.read().height(points[0]);
            }
            if tick == 8 {
                let field = f.read();
                end = points.map(|p| field.height(p));
            }
        }
        (start, end)
    };
    // Pressure and volume agree at the ends of the pulse. Only the
    // coordinates during it differ. With a fixed reference the extra
    // pressure accelerates water down instead of lifting the body.
    let (shift, _) = run(1, 18_000., true);
    let (_, waves) = run(2, 18_000., false);
    let (_, loaded) = run(3, 18_000., false);
    let (motion, stepped) = run(4, 18_000., true);
    let (bare, residual) = run(5, 0., true);
    eprintln!(
        "first step {shift} / {motion} / {bare}, after pulse {waves:?} / {loaded:?} / {stepped:?} / {residual:?}"
    );
    assert!(shift > 0.1 && motion.abs() < 0.002 && (motion - bare).abs() < 2e-5);
    assert!(loaded.iter().any(|h| h.abs() > 0.001));
    for ((a, b), (c, d)) in waves
        .into_iter()
        .zip(loaded)
        .zip(stepped.into_iter().zip(residual))
    {
        // With no draw inside the pulse, changing coordinates cancels
        // exactly. Separate steps also damp the intervening wave crests.
        assert!((a - b).abs() < 2e-5);
        assert!((c - d).abs() < 2e-5);
        assert!((b - c).abs() < 0.00015);
    }
}

#[test]
fn a_swept_volume_launches_height_before_potential_on_both_sides() {
    use thrum_water_model::SweptVolume;
    let Some(mut f) = Fixture::with_focus(
        terrain(|_| -2.0),
        Some(Limits::default()),
        None,
        false,
        Some([0.; 2]),
    ) else {
        return;
    };
    let mut reference = 0.;
    for run in 1..=3 {
        f.timeline(run);
        f.draw(0);
        let size = if run == 2 { 2_f32 } else { 1. };
        for id in 0..2 {
            let sign = if id == 0 { -1. } else { 1. };
            let v = SweptVolume {
                place: [sign * 0.75, 0.],
                volume: sign * f64::from(size) * 0.007,
                depth: 0.,
                fraction: 1.,
            };
            f.mailbox().post_displacement(id, 4, 0.24, v);
            f.mailbox().post_displacement(id, 4, 0.24, v);
        }
        if run != 3 {
            f.draw(2);
        }
        f.discard(4);
        f.capture();
        f.draw(4);
        let wave = f.read();
        let [a, b] = [-0.75, 0.75].map(|x| wave.height([x, 0.]));
        let p = wave.level(0).iter().map(|q| q[1].abs()).fold(0., f32::max);
        eprintln!("exchange {run} at the two faces {a}, {b}, peak potential {p}");
        let peak = size * 0.007 / (std::f32::consts::TAU * 0.24 * 0.24);
        assert!((b - peak).abs() < 0.00002 && (b + a).abs() < 0.00001 && p < 1e-6);
        if run == 1 {
            reference = b;
        }
        assert!((b - reference * size).abs() < 2e-6);
        f.draw(6);
        assert!(f.read().level(0).iter().any(|q| q[1].abs() > 1e-6));
    }
}

#[test]
fn a_collision_changes_velocity_at_contact_and_entrains_air_afterwards() {
    use thrum_water::interaction::Collision;
    let Some(mut f) = Fixture::with_focus(
        terrain(|_| -2.0),
        Some(Limits::default()),
        Some((Fixture::spectrum(None), [0.; 2])),
        false,
        Some([0.; 2]),
    ) else {
        return;
    };
    let air = |f: &Fixture| {
        let (page, cells) = f.foam();
        let count = usize::try_from(page.side * page.side).expect("foam plane fits");
        let start = page.banks[1] * 2 * count;
        cells[start..start + count]
            .iter()
            .map(|stock| stock[0])
            .sum::<f32>()
    };
    let strike = Impulse {
        radius: 0.224,
        ..impact(4, 17, 0., 195.)
    };
    let mut reference_level = 0.;
    let mut reference_air = 0.;
    for (run, stride) in [(1, 1_u64), (2, 2), (3, 4)] {
        f.timeline(run);
        f.draw(0);
        f.mailbox()
            .post_collision(strike, 958., 1., Collision::Sphere(strike.radius));
        let mut tick = stride;
        while tick < 4 {
            f.draw(tick);
            tick += stride;
        }
        f.discard(4);
        f.capture();
        f.draw(4);
        let field = f.read();
        let mut impulse = 0.0_f32;
        for cell in field.level(0) {
            assert_eq!(cell[0], 0., "no displacement before submergence");
            impulse = impulse.max(cell[1].abs());
        }
        assert!(impulse > 0.1);
        assert_eq!(air(&f), 0.);
        f.discard(5);
        f.draw(5);
        let level = f.read().height([0.; 2]);
        let bubbles = air(&f);
        eprintln!("stride {stride}, potential {impulse}, next height {level}, air {bubbles}");
        assert!(level < -0.01 && bubbles > 0.);
        if run == 1 {
            reference_level = level;
            reference_air = bubbles;
        }
        assert!((level - reference_level).abs() < 1e-4);
        assert!((bubbles - reference_air).abs() < 1e-4);
    }
}

#[test]
fn a_cavity_returns_water_after_its_own_splash() {
    let Some(mut f) = Fixture::with_focus(
        terrain(|_| -2.0),
        Some(Limits::default()),
        None,
        false,
        Some([0.; 2]),
    ) else {
        return;
    };
    let mut trace = |timeline, cavity, discard| {
        f.timeline(timeline);
        f.draw(0);
        let hit = Impulse {
            radius: 0.224,
            ..impact(1, 21, 0., 195.)
        };
        if cavity {
            f.mailbox().post_sphere_entry(hit, 958., hit.radius);
        } else {
            f.mailbox().post_impact(hit, 958.);
        }
        let mut trace = Vec::new();
        for tick in (2..=96).step_by(2) {
            if discard && tick == 56 {
                f.discard(56);
                f.capture();
            }
            f.draw(tick);
            if [8, 34, 54, 68, 78, 82, 96].contains(&tick) {
                let field = f.read();
                trace.push(std::array::from_fn::<_, 32, _>(|i| {
                    let step = u16::try_from(i).expect("short section");
                    field.height([f32::from(step) / 16., 0.])
                }));
            }
        }
        trace
    };
    let solid = trace(10, false, false);
    let pocket = trace(11, true, false);
    let retry = trace(12, true, true);
    assert_eq!(pocket, retry);
    // Before the throat drains, both fields must be the same wave
    // scaled by the part of the momentum that entered immediately.
    let share = pocket[0][0] / solid[0][0];
    assert!((0.82..0.88).contains(&share));
    let residual: Vec<_> = solid
        .iter()
        .zip(&pocket)
        .map(|(x, y)| {
            x.iter()
                .zip(y)
                .map(|(a, b)| (b - a * share).abs())
                .fold(0., f32::max)
        })
        .collect();
    eprintln!("first share {share}, returning wave heights {residual:?}");
    assert!(residual[1] < 1e-5);
    assert!(residual[3..].iter().any(|&h| h > 0.003));
}

#[test]
fn a_skipping_stones_ripples_reinforce_and_cancel_in_the_same_water() {
    // Two successive contacts, representative of a 16 cm diameter
    // skipping stone. Move the camera between independent replays.
    let Some(mut f) = Fixture::with_focus(
        terrain(|_| -1.0),
        Some(Limits::default()),
        None,
        false,
        Some([3., 0.]),
    ) else {
        return;
    };
    let mut run = |which: u64| {
        f.timeline(which);
        f.move_camera(if which == 1 { -8. } else { 14. });
        f.draw(0);
        for (tick, x, p, id) in [(1, 2.1, 4.7, 1), (21, 3.98, 3.24, 2)] {
            if which & id != 0 {
                f.mailbox().post_impulse(Impulse {
                    radius: 0.08,
                    ..impact(tick, id, x, p)
                });
            }
        }
        for tick in (2..=158).step_by(2) {
            f.draw(tick);
        }
        let field = f.read();
        let pitch = field.endpoint.cell_metres[0];
        let bank = field.endpoint.endpoints[1];
        assert_eq!(pitch, 0.0625);
        assert_eq!(bank.origins[0], [-5., -8.]);
        (-30_i16..=30)
            .flat_map(|z| {
                (-24_i16..=24).map(move |x| [3. + pitch * f32::from(x), pitch * f32::from(z)])
            })
            .map(|p| field.height(p))
            .collect::<Vec<_>>()
    };
    let a = run(1);
    let b = run(2);
    let total = run(3);
    let mut worst = 0_f32;
    let mut crest = 0_f32;
    let mut null = 0_f32;
    for ((x, y), z) in a.into_iter().zip(b).zip(total) {
        worst = worst.max((x + y - z).abs());
        if x > 0. && y > 0. {
            crest = crest.max(z - x.max(y));
        }
        if x * y < 0. {
            null = null.max(x.abs().min(y.abs()) - z.abs());
        }
    }
    println!("overlap, metres: gain={crest}, cancellation={null}, residual={worst}");
    assert!(
        crest > 0.0002 && null > 0.0002,
        "gain {crest}, cancellation {null}"
    );
    assert!(worst < 0.00001, "superposition error {worst}");
}

#[test]
fn moving_pressure_answers_from_its_submitted_endpoints() {
    let Some(mut fixture) = Fixture::new(terrain(|_| -4.0), Limits::default()) else {
        return;
    };
    fixture.draw(0);
    let probes = [[-7.25, 2.5], [-5.375, 2.75], [-3.0, 3.0], [-10.0, -2.5]];
    let mut peak = 0.0_f64;
    let mut error = 0.0_f64;
    let mut speed = 0.0_f64;
    let mut final_place = [0.0; 2];
    for tick in (8..=240).step_by(8) {
        for tick in (tick - 7)..=tick {
            let time = tick as f64 / 60.0;
            let (place, heading) = if time < 1.3 {
                ([-10.0 + 6.0 * time, 0.0], 0.0)
            } else if time < 2.5 {
                let angle = (time - 1.3) * 1.3;
                ([-2.2 + 4.6 * angle.sin(), 4.6 * (1.0 - angle.cos())], angle)
            } else if time < 3.2 {
                (final_place, 1.56)
            } else {
                ([final_place[0], 4.55 + (time - 3.2) * 10.0], 1.56)
            };
            final_place = place;
            fixture
                .mailbox()
                .post_bodies(tick, Some(1), vec![pressure(1, place, heading)]);
        }
        fixture.draw(tick);
        fixture.query().post(
            fixture.endpoint(tick - 1),
            vec![BodyQuery {
                id: 99,
                generation: 1,
                points: probes
                    .map(|position| QueryPoint {
                        position,
                        radius: 0.0,
                        use_tick: tick,
                    })
                    .to_vec(),
            }],
        );
        fixture.ask_query();
        let witness = fixture.read();
        assert_eq!(
            witness.endpoint.endpoints.map(|endpoint| endpoint.tick),
            [tick - 8, tick]
        );
        let answers = fixture.query().drain(fixture.endpoint(tick), Fixture::STEP);
        for (answer, point) in answers[0].points.iter().zip(probes) {
            let actual = answer.surface.sample.height;
            let expected = f64::from(witness.height(point));
            peak = peak.max(expected.abs());
            error = error.max((actual - expected).abs());
            let velocity = answer.surface.sample.velocity;
            for (v, model) in [velocity[0], velocity[2]]
                .into_iter()
                .zip(witness.horizontal_velocity(point))
            {
                speed = speed.max(v.abs());
                assert!(
                    (v - f64::from(model)).abs() < 2e-5,
                    "tick {tick}, {point:?}: orbital speed {v} vs {model}"
                );
            }
            assert!(
                (actual - expected).abs() < 0.000_02,
                "tick {tick}, {point:?}: {actual} != {expected}"
            );
        }
    }
    assert!(
        peak > 0.015,
        "proof requires a wave far above its 20 micrometre tolerance"
    );
    assert!(speed > 0.01, "must excite an observable current: {speed}");
    eprintln!("Metal endpoint query peak {peak:.6} m, maximum error {error:.7} m");

    // Move more than either entire window on one frame, with no source.
    // Old water must disappear from both levels, and cannot wrap.
    fixture.mailbox().post_bodies(
        241,
        Some(1),
        vec![BodyPressure {
            force: 0.0,
            ..pressure(1, [850.0, 900.0], 0.0)
        }],
    );
    fixture.draw(241);
    let witness = fixture.read();
    assert!(
        witness
            .level(0)
            .iter()
            .chain(witness.level(1))
            .copied()
            .all(on_rest)
    );
    // Reuse the cleared windows and query ring for a new waterplane.
    waterplane_radiates_changes(&mut fixture, 242);
}

#[test]
fn barrier_keeps_disconnected_water_at_exact_rest_and_counts_refused_sources() {
    // With one-metre bed spacing the two zero crossings are -0.5 m and 1.5 m.
    let bar = terrain(|x| if (0.0..2.0).contains(&x) { 4.0 } else { -4.0 });
    let Some(mut fixture) = Fixture::new(
        bar,
        Limits {
            solves: 3,
            impulses: 2,
            bodies: 2,
        },
    ) else {
        return;
    };
    fixture.draw(0);
    fixture
        .mailbox()
        .post_impulse(impact(1, 90, -4.0, 64_000.0));
    fixture.mailbox().post_impulse(impact(1, 10, -4.0, 400.0));
    fixture.mailbox().post_impulse(impact(1, 20, 6.0, 400.0));
    fixture.mailbox().post_bodies(
        1,
        Some(1),
        vec![pressure(1, [-4.0, 0.0], 0.0), pressure(2, [6.0, 0.0], 0.0)],
    );
    fixture.query().post(
        fixture.endpoint(0),
        vec![BodyQuery {
            id: 2,
            generation: 1,
            points: vec![QueryPoint {
                position: [6.0, 0.0],
                radius: 0.0,
                use_tick: 1,
            }],
        }],
    );
    fixture.draw(1);
    let report = fixture
        .report
        .lock()
        .expect("water report")
        .interaction
        .expect("interaction");
    assert_eq!(report.refused_impulses, 1);
    assert_eq!(report.refused_regions, [2, 2]);
    assert_eq!(report.regions, [2, 2]);
    assert_eq!(report.solves, [3, 2]);
    let witness = fixture.read();
    let answer = &fixture.query().drain(fixture.endpoint(1), Fixture::STEP)[0].points[0].surface;
    assert!(answer.wet, "the refused body must be over water");
    assert_eq!(answer.sample.height.to_bits(), 0);
    eprintln!(
        "Metal refused body height over wet cells: {} m",
        answer.sample.height
    );
    for level in 0..2 {
        let [origin, _] = witness.endpoint.endpoints[1].origins[level];
        let spacing = Witness::CELL_METRES[level];
        for (i, value) in witness.level(level).iter().enumerate() {
            let x = (i % Witness::SIDE) as f32 * spacing + origin;
            if (3.0..TERRAIN_WIDTH / 2.0).contains(&x) {
                assert!(
                    on_rest(*value),
                    "wet region opposite the bar: {x}, {value:?}"
                );
            }
        }
    }

    drop(witness);
    drop(fixture);

    // Repeat with both wet regions admitted. No dropped solve can explain
    // the exact zero beyond the bar in this second run.
    let Some(mut fixture) = Fixture::new(
        terrain(|x| if (0.0..2.0).contains(&x) { 4.0 } else { -4.0 }),
        Limits::default(),
    ) else {
        return;
    };
    fixture.draw(0);
    fixture.mailbox().post_impulse(impact(1, 10, -4.0, 400.0));
    for tick in (1..=89).step_by(8) {
        fixture.draw(tick);
    }
    let witness = fixture.read();
    let mut peak = 0.0_f32;
    for level in 0..2 {
        let [origin, _] = witness.endpoint.endpoints[1].origins[level];
        let spacing = Witness::CELL_METRES[level];
        for (i, value) in witness.level(level).iter().enumerate() {
            let x = (i % Witness::SIDE) as f32 * spacing + origin;
            if (3.0..TERRAIN_WIDTH / 2.0).contains(&x) {
                assert!(
                    on_rest(*value),
                    "wet region opposite the bar: {x}, {value:?}"
                );
            } else if x < -1.0 {
                peak = peak.max(value[0].abs());
            }
        }
    }
    assert!(peak > 0.000_01);
}

#[test]
fn impact_is_applied_once_at_the_named_tick_and_scales_with_impulse() {
    let Some(mut fixture) = Fixture::new(terrain(|_| -4.0), Limits::default()) else {
        return;
    };
    fixture.draw(0);
    fixture.mailbox().post_impulse(impact(2, 8, 0.0, 200.0));
    fixture.mailbox().post_impulse(impact(2, 8, 0.0, 5_000.0));
    let solves = |f: &Fixture| f.report.lock().unwrap().interaction.unwrap().solves;
    fixture.draw(1);
    assert_eq!(solves(&fixture), [0; 2]);
    assert_eq!(fixture.read().height([0.0; 2]).to_bits(), 0);
    fixture.draw(2);
    assert!(solves(&fixture)[0] > 0);
    let small = fixture.read();
    assert!(small.height([0.0; 2]) < -0.002);
    fixture.draw(2);
    assert!(
        small.cells == fixture.read().cells,
        "repeat changed the wake"
    );
    fixture.draw(3);
    assert!(solves(&fixture)[0] > 0);
    let evolved = fixture.read().height([1.0, 0.0]);
    fixture.timeline(2);
    fixture.draw(4);
    assert_eq!(fixture.read().height([0.0; 2]).to_bits(), 0);
    fixture.draw(5);
    assert_eq!(solves(&fixture), [0; 2]);
    fixture.mailbox().post_impulse(impact(6, 8, 0.0, 400.0));
    fixture.draw(6);
    assert!((fixture.read().height([0.0; 2]) - 2.0 * small.height([0.0; 2])).abs() < 0.000_001);
    fixture.draw(7);
    assert!((fixture.read().height([1.0, 0.0]) - 2.0 * evolved).abs() < 0.000_001);

    // A drop can name a tick caught up between presentations. Its near
    // window follows the drop, even away from the scene's original origin.
    fixture.mailbox().post_impulse(impact(10, 9, 120.0, 400.0));
    fixture.draw(12);
    let witness = fixture.read();
    assert!(witness.height([120.0, 0.0]) < -0.005);
    assert!(witness.endpoint.endpoints[1].origins[0][0] > 80.0);
    check_entry_pair(&mut fixture);
}

// Compare the compact Fourier source to two ordinary Gaussian impulses
// on a clean timeline, including the sign and amplitude of both lobes.
fn check_entry_pair(fixture: &mut Fixture) {
    use std::f64::consts::PI;
    use thrum_water::{
        foam::{Contact, Hull, Propeller, Waterline},
        interaction::{DENSITY, Entry},
    };
    let contact = Contact {
        hull: Hull {
            place: [0.; 2],
            forward: [1., 0.],
            extent: [3., 0.75],
            velocity: [6., 0.],
            drag_power: 3200.,
        },
        waterline: Some(Waterline {
            transom: 0.6,
            areas: [4., 3.],
            yaw: 0.,
        }),
        propeller: Some(Propeller {
            thrust: [1000., 0.],
            depth: 0.45,
        }),
    };
    fixture.timeline(3);
    fixture.draw(14);
    let mut entry = Entry::new(0);
    for tick in 15..=17 {
        entry.post(fixture.mailbox(), tick, 1. / 60., contact, [0.; 2]);
        fixture.mailbox().post_bodies(
            tick,
            Some(0),
            vec![BodyPressure {
                force: 0.,
                ..pressure(0, [0.; 2], 0.)
            }],
        );
        fixture.draw(tick);
    }
    let paired = fixture.read();
    fixture.timeline(4);
    fixture.draw(18);
    // Parabolic bow, normal flux proportional to x. Midpoint rule
    // moments of x and 1-x² at N=16.
    let d = 1. / (4. * 16. * 16.);
    let at = [2. * (1. - d), 0.375 * (1. + 2. * d)];
    let (sin, cos) = (17. * PI * (3. - 5_f64.sqrt())).sin_cos();
    let radius = 0.25_f64;
    let energy = 3200. / 64. * 3. / 60.;
    let j = (energy * 4. * PI.sqrt() * f64::from(DENSITY) * radius.powi(3)).sqrt();
    for (id, s) in [(0, 1.), (1, -1.)] {
        fixture.mailbox().post_impulse(Impulse {
            tick: 19,
            id,
            place: [at[0] + s * radius * cos, at[1] + s * radius * sin],
            radius,
            vertical: s * j,
        });
    }
    fixture.mailbox().post_bodies(
        19,
        Some(0),
        vec![BodyPressure {
            force: 0.,
            ..pressure(0, [0.; 2], 0.)
        }],
    );
    fixture.draw(19);
    let explicit = fixture.read();
    let (mut peak, mut error) = (0_f32, 0_f32);
    let mut force_error = 0_f64;
    for i in -5..6 {
        for k in -5..6 {
            let at = [2. + 0.25 * i as f32, 0.5 + 0.25 * k as f32];
            let expected = explicit.height(at);
            peak = peak.max(expected.abs());
            error = error.max((expected - paired.height(at)).abs());
            let head = entry.head(at.map(f64::from));
            force_error = force_error.max((head - f64::from(paired.height(at))).abs());
        }
    }
    assert!(
        peak > 1e-4 && error < 1e-3 * peak,
        "entry peak {peak:.7} m, projection residual {error:.8} m"
    );
    assert!(
        force_error < 0.25 * f64::from(peak),
        "entry peak {peak:.7} m, force estimate residual {force_error:.8} m"
    );
}

#[test]
fn admitted_impulses_survive_future_pages_and_discard() {
    let Some(mut fixture) = Fixture::new(terrain(|_| -4.0), Limits::default()) else {
        return;
    };
    fixture.draw(0);
    for tick in 1..=33 {
        fixture.mailbox().post_impulse(impact(tick, 8, 0.0, 400.0));
        fixture.mailbox().post_bodies(tick, None, Vec::new());
    }
    fixture.discard(1);
    assert_eq!(fixture.read().endpoint.endpoints.map(|e| e.tick), [0, 0]);
    fixture.draw(1);
    let height = fixture.read().height([0.0; 2]);
    let report = fixture
        .report
        .lock()
        .expect("water report")
        .interaction
        .expect("interaction");
    eprintln!("Metal tick-1 impulse with 32 later pages queued: {height:.6} m");
    assert!(height < -0.005);
    assert_eq!(report.refused_impulses, 0);
    assert_eq!(report.dropped_ticks, 0);
}

#[test]
fn endpoint_clock_keeps_discarded_and_capture_frames_out_of_history() {
    let Some(mut fixture) = Fixture::new(terrain(|_| -4.0), Limits::default()) else {
        return;
    };
    fixture.discard(0);
    assert!(
        fixture.witness().is_none(),
        "discard published initial banks"
    );
    assert!(
        fixture
            .report
            .lock()
            .expect("water report")
            .interaction
            .is_none()
    );
    fixture.draw(1);
    let initial = fixture.read();
    assert_eq!(initial.endpoint.endpoints.map(|e| e.tick), [1, 1]);
    assert!(initial.cells.iter().copied().all(on_rest));
    fixture.mailbox().post_impulse(impact(2, 1, 0.0, 300.0));
    fixture.draw(2);
    let original = fixture.read();
    fixture.discard(4);
    fixture.capture();
    let retained = fixture.read();
    assert!(
        original.cells == retained.cells,
        "discard or capture changed the wake"
    );
    assert_eq!(retained.endpoint.endpoints.map(|e| e.tick), [1, 2]);
    fixture.draw(16);
    let report = fixture
        .report
        .lock()
        .expect("water report")
        .interaction
        .expect("interaction");
    assert_eq!(report.endpoints, Some([2, 16]));
    assert_eq!(report.dropped_ticks, 6);
    fixture.draw(7);
    let backwards = fixture.read();
    assert_eq!(backwards.endpoint.endpoints.map(|e| e.tick), [7, 7]);
    assert!(backwards.cells.iter().copied().all(on_rest));
    fixture.timeline(3);
    fixture.draw(8);
    assert_eq!(fixture.read().endpoint.endpoints.map(|e| e.tick), [8, 8]);
    fixture.mailbox().post_impulse(impact(9, 7, 0.0, 300.0));
    fixture.draw(9);
    assert!(fixture.read().height([0.0; 2]) < -0.002);
    fixture.replace_device();
    fixture.draw(9);
    let replaced = fixture.read();
    assert_eq!(replaced.endpoint.endpoints.map(|e| e.tick), [9, 9]);
    assert!(replaced.cells.iter().copied().all(on_rest));
}

fn on_rest(cell: [f32; 2]) -> bool {
    cell.map(|v| v.to_bits() & 0x7fff_ffff) == [0; 2]
}

#[test]
fn a_shared_frequency_is_emitted_by_its_own_level() {
    let Some(mut fixture) = Fixture::new(terrain(|_| -1000.0), Limits::default()) else {
        return;
    };
    fixture.draw(0);
    fixture.mailbox().post_impulse(impact(1, 4, 0.0, 800.0));
    fixture.draw(1);
    let witness = fixture.read();
    let amplitude = |level, wavelength: f64| {
        let spacing = f64::from(Witness::CELL_METRES[level]);
        let [real, imaginary] = witness.level(level).iter().enumerate().fold(
            [0.0, 0.0],
            |[real, imaginary], (index, cell)| {
                let x = (index % Witness::SIDE) as f64 * spacing;
                let (sin, cos) = (x * std::f64::consts::TAU / wavelength).sin_cos();
                let value = f64::from(cell[1]);
                [real + value * cos, imaginary + value * sin]
            },
        );
        real.hypot(imaginary) * spacing * spacing
    };
    let long = [amplitude(0, 32.0), amplitude(1, 32.0)];
    let short = [amplitude(0, 8.0), amplitude(1, 8.0)];
    eprintln!("Metal potential amplitudes (near/far), 32 m {long:?}, 8 m {short:?}");
    assert!(long[1] > 0.4 && long[0] < long[1] * 0.15);
    assert!(short[0] > 0.4 && short[1] < short[0] * 0.15);
}

#[test]
fn a_hitch_puts_pressure_along_the_path() {
    let Some(mut fixture) = Fixture::new(terrain(|_| -1000.0), Limits::default()) else {
        return;
    };
    fixture.draw(0);
    for tick in 1..=8 {
        fixture.mailbox().post_bodies(
            tick,
            Some(1),
            vec![pressure(1, [tick as f64 - 4.0, 0.0], 0.0)],
        );
    }
    fixture.draw(8);
    let wake = fixture.read();
    assert_eq!(wake.endpoint.endpoints.map(|e| e.tick), [0, 8]);
    let heights = [-3.0, 0.0, 4.0].map(|x| wake.height([x, 0.0]));
    eprintln!("Metal pressure along the eight-tick hitch: {heights:?}");
    assert!(heights.into_iter().all(|height| height < -0.006));
}

#[test]
fn a_uniform_current_advects_the_ring_and_source_sum_matches_the_beach() {
    let mut centroids = [0.0; 2];
    for (speed, centroid) in [0.0, 1.25].into_iter().zip(&mut centroids) {
        let Some(mut fixture) = Fixture::new(current(speed), Limits::default()) else {
            return;
        };
        fixture.draw(0);
        fixture.mailbox().post_impulse(impact(1, 0, 0.0, 400.0));
        for tick in (1..=97).step_by(8) {
            fixture.draw(tick);
        }
        let field = fixture.read();
        let origin = f64::from(field.endpoint.endpoints[1].origins[0][0]);
        let mut sum = 0.0;
        let mut energy = 0.0;
        let mut moment = 0.0;
        for (index, cell) in field.level(0).iter().enumerate() {
            let x = origin + (index % Witness::SIDE) as f64 * 0.25;
            let square = f64::from(cell[0]).powi(2);
            sum += x * square;
            moment += x * x * square;
            energy += square;
        }
        *centroid = sum / energy;
        assert!(
            moment / energy - centroid.powi(2) > 1.0,
            "ring did not spread"
        );
    }
    let travelled = centroids[1] - centroids[0];
    eprintln!("Metal ring advanced {travelled:.4} m with uniform 1.25 m/s current in 1.6 s");
    assert!((travelled - 2.0).abs() < 0.12);
    source_sum::crossing();
}

#[test]
#[expect(
    clippy::cast_possible_truncation,
    reason = "seed the production field in its f32 format"
)]
fn a_half_dry_window_absorbs_an_incoming_packet() {
    let Some(mut fixture) = Fixture::new(shore(), Limits::default()) else {
        return;
    };
    fixture.draw(0);
    // Activate the wave level before replacing its entire near bank
    // with an incoming packet. The injected bank is invisible to the
    // CPU until a real source marks that level as live.
    fixture
        .mailbox()
        .post_bodies(1, None, vec![pressure(1, [-9.0, 0.0], 0.0)]);
    fixture.draw(1);
    assert!(fixture.report.lock().unwrap().interaction.unwrap().solves[0] > 0);
    let k = std::f64::consts::TAU / 2.5;
    let dispersion = k * (1.8 * k).tanh();
    let potential_amplitude = (9.81 / dispersion).sqrt();
    fixture.seed_near(|x, z| {
        let along = x + 9.0;
        let envelope = 0.025 * (-0.5 * ((along / 1.8).powi(2) + (z / 3.0).powi(2))).exp();
        let (sin, cos) = (k * along).sin_cos();
        if x >= 0.0 {
            [0.0; 2]
        } else {
            [
                (envelope * cos) as f32,
                (envelope * potential_amplitude * sin) as f32,
            ]
        }
    });
    let initial = fixture.read();
    let arriving: f64 = initial
        .level(0)
        .iter()
        .map(|cell| f64::from(cell[0]).powi(2))
        .sum();
    let mut returning = 0.0_f64;
    for tick in (8..=1_312).step_by(8) {
        fixture.draw(1 + tick);
        if (832..=1_312).contains(&tick) && tick % 32 == 0 {
            let wake = fixture.read();
            let energy = wake
                .level(0)
                .iter()
                .enumerate()
                .filter_map(|(index, cell)| {
                    let x = (index % Witness::SIDE) as f32 * 0.25 - 32.0;
                    assert!(x < 0.0 || on_rest(*cell), "dry half has a wave at {x}");
                    (x < -2.0).then_some(f64::from(cell[0]).powi(2))
                })
                .sum::<f64>();
            returning = returning.max(energy);
        }
    }
    let ratio = returning / arriving;
    eprintln!("Metal half-dry sloping shore returned {ratio:.3} of incident squared height");
    assert!(
        arriving > 0.03 && ratio < 0.1,
        "returning shore energy {ratio:.4}"
    );
}

fn waterplane_radiates_changes(fixture: &mut Fixture, base: u64) {
    use thrum_water::interaction::Waterplane;

    let post = |f: &Fixture, tick, force| {
        f.mailbox().post_loads(
            base + tick,
            Some(3),
            Vec::new(),
            &[Waterplane {
                id: 3,
                place: [0.0, 0.0],
                heading: 0.31,
                half_extent: [1.5, 0.7],
                spread: 0.25,
                force,
            }],
        );
    };
    let probes = [[0.0, 0.0], [0.2, 0.6], [0.6, -0.8], [1.5, 0.3], [2.25, 0.0]];
    post(fixture, 0, 18000.0);
    fixture.draw(base);
    // Launching onto empty water is itself a pressure change.
    assert!(fixture.read().height([0.0, 0.0]).abs() > 0.001);
    // A settled initial condition starts with the same load on both
    // endpoints. It must not continue to throw waves from a mooring.
    fixture.timeline(3);
    fixture.draw(base);
    for tick in 1..=16 {
        post(fixture, tick, 18000.0);
        if tick == 8 || tick == 16 {
            fixture.draw(base + tick);
            let field = fixture.read();
            for p in probes {
                assert!(
                    field.height(p).abs() < 2e-5,
                    "a moored hull should not radiate"
                );
            }
        }
    }
    // Same first and last force. Dropping the intervening ticks would
    // erase the entire pulse. All readers must see the radiated field.
    for tick in 17..=24 {
        post(
            fixture,
            tick,
            if (19..=22).contains(&tick) {
                32000.0
            } else {
                18000.0
            },
        );
    }
    fixture.draw(base + 24);
    let query = |id| BodyQuery {
        id,
        generation: 0,
        points: probes
            .map(|position| QueryPoint {
                position,
                radius: 0.0,
                use_tick: base + 24,
            })
            .to_vec(),
    };
    fixture
        .query()
        .post(fixture.endpoint(base + 23), vec![query(3), query(90)]);
    fixture.ask_query();
    let witness = fixture.read();
    let answers = fixture
        .query()
        .drain(fixture.endpoint(base + 24), Fixture::STEP);
    assert_eq!(answers.len(), 2);
    let mut peak = 0.0_f32;
    for answer in answers {
        for (point, p) in answer.points.iter().zip(probes) {
            let h = witness.height(p);
            peak = peak.max(h.abs());
            assert!(
                (point.surface.sample.height - f64::from(h)).abs() < 2e-5,
                "double correction at {p:?}"
            );
        }
    }
    assert!(peak > 0.001, "pulse height {peak}");
}
