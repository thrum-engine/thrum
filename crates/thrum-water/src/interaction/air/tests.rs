use super::*;
use std::time::Duration;
use thrum_water_model::{Bed, Body, BodyKind, Impulse, Profile, Stage};

fn pool(depth: f64) -> Map {
    let bed = Bed::new([-8.; 2], 1., [17; 2], vec![-depth; 17 * 17]).unwrap();
    Map::prepare(
        bed,
        vec![Body {
            name: "pool".into(),
            kind: BodyKind::Sea,
            level: 0.,
            stage: Stage {
                min: 0.,
                max: 0.,
                value: 0.,
            },
            fetch: 10_000.,
            gains: [0.; 4],
        }],
        Profile {
            margin_height: 0.3,
            swash_ratio: 0.5,
        },
    )
    .unwrap()
}

fn at(tick: u64) -> EffectTime {
    EffectTime {
        epoch: 1,
        timeline: 0,
        tick,
        tick_duration: Duration::from_millis(10),
        alpha: 0.5,
        display_phase: 0.5,
        capture: false,
    }
}

fn strike() -> Kick {
    let mut kick = Kick::impact(
        Impulse {
            id: 1,
            tick: 20,
            place: [0.; 2],
            radius: 0.2,
            vertical: 180.,
        },
        800.,
    );
    kick.remaining = Some(0.25);
    kick.cavity = 0.2;
    kick.air = Intake::Pocket(Descent {
        level: -0.02,
        velocity: [0., -9., 0.],
        drag: 0.4,
    });
    kick
}

#[test]
fn the_air_path_follows_entry_then_rises_from_the_bed_or_the_seal() {
    let hit = strike();
    let deep = pool(4.);
    let shallow = pool(0.56);
    let far = Release::new(&hit, &deep).unwrap();
    let near = Release::new(&hit, &shallow).unwrap();
    let early = far.sample(at(25), &deep).unwrap();
    assert!((0.38..0.45).contains(&early.radii[1]));
    assert!(early.drift[3] < 0.);
    let open = far.sample(at(44), &deep).unwrap();
    let close = near.sample(at(44), &shallow).unwrap();
    assert!(open.radii[1] > 1.45 && open.radii[1] < 2.);
    assert!(close.radii[1] < 0.56 && close.radii[1] > 0.31);
    assert_eq!(open.shape[2], 0.);
    for plume in [far, near] {
        assert!(plume.volume * plume.depth * GRAVITY * WATER_DENSITY <= 0.065 * hit.work_j + 1e-10);
    }
    let lower = far.sample(at(55), &deep).unwrap();
    let upper = far.sample(at(155), &deep).unwrap();
    let displacement = upper.centre[1] - lower.centre[1];
    assert!((0.26..0.27).contains(&displacement));
    assert_eq!(upper.centre[3], lower.centre[3]);
    assert!(near.sample(at(250), &shallow).is_none());
    assert!(far.sample(at(250), &deep).is_some());
    assert!(far.sample(at(1100), &deep).is_none());
}

#[test]
fn oblique_load_uses_travel_and_current_without_a_vertical_void() {
    let map = pool(4.);
    let mut contact = strike();
    contact.air = Intake::Wetted;
    assert!(Release::new(&contact, &map).is_none());
    contact.air = Intake::Splash;
    contact.cavity = 0.;
    contact.horizontal = [240., 0.];
    contact.spray_path = Some(super::super::SprayPath {
        place: [1., 2.],
        remaining: Some(0.5),
        travel: [0., 1., 0.1, 0.25],
    });
    let mut release = Release::new(&contact, &map).unwrap();
    release.current = [1.5, 0.];
    let halfway = release.sample(at(25), &map).unwrap();
    assert!((halfway.centre[0] - 1.075).abs() < 1e-6);
    assert!((halfway.centre[2] - 2.25).abs() < 1e-6);
    assert!((halfway.radii[0] - 0.45).abs() < 1e-6);
    assert_eq!(halfway.shape[3], 0.);
    let late = release.sample(at(31), &map).unwrap();
    assert!(late.centre[3] > halfway.centre[3]);
    assert!((late.centre[2] - 2.5).abs() < 1e-6);
    contact.spray_vertical = 0.01;
    assert!(Release::new(&contact, &map).is_none());
}

#[test]
fn draws_cannot_admit_an_impact_early_or_repeat_it_on_a_retry() {
    let map = pool(1.);
    let mut air = Suspension::default();
    let mut out = Plumes::zeroed();
    let hit = strike();
    let begin = at(20);
    let shown = EffectTime { alpha: 1., ..begin };
    for _ in 0..2 {
        air.record(&map, begin, true, &[hit]);
        assert_eq!(air.sample(&map, begin, true, &mut out), 0);
        assert_eq!(air.sample(&map, shown, true, &mut out), 1);
        assert_eq!(air.sample(&map, shown, false, &mut out), 0);
    }
    air.submit();
    assert_eq!(
        air.sample(
            &map,
            EffectTime {
                capture: true,
                ..shown
            },
            false,
            &mut out
        ),
        1
    );
    air.record(&map, at(23), false, &[]);
    air.submit();
    assert_eq!(air.sample(&map, at(24), false, &mut out), 1);
    air.record(&map, at(24), true, &[]);
    assert_eq!(air.sample(&map, at(24), true, &mut out), 0);
    air.record(&map, at(24), false, &[hit; LIMIT + 4]);
    assert_eq!(air.sample(&map, at(24), true, &mut out), LIMIT);
    assert_eq!(size_of::<Plumes>(), LIMIT * 80);
}
