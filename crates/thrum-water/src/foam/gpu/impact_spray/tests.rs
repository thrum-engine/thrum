use super::*;
use std::time::Duration;
use thrum_water_model::Impulse;

fn at(tick: u64) -> EffectTime {
    EffectTime {
        epoch: 1,
        timeline: 0,
        tick,
        tick_duration: Duration::from_millis(20),
        alpha: 0.5,
        display_phase: 0.5,
        capture: false,
    }
}

fn stone(tick: u64) -> Kick {
    Kick::impact(
        Impulse {
            id: 0,
            tick,
            place: [1., 3.],
            radius: 0.04,
            vertical: 0.8,
        },
        2.,
    )
}

#[test]
fn a_mid_tick_collision_keeps_its_fraction_on_a_held_frame() {
    let mut kick = stone(20);
    kick.remaining = Some(0.25);
    let at_contact = Bank::default().stage(at(20), 1, [0.; 2], &[kick], |_| Some(1.));
    assert!((at_contact.data.contacts[0].position_age[3] + 0.005).abs() < 1e-7);
    let later = at_contact.stage(
        EffectTime {
            alpha: 1.,
            ..at(20)
        },
        1,
        [0.; 2],
        &[],
        |_| None,
    );
    assert!((later.data.contacts[0].position_age[3] - 0.005).abs() < 1e-7);
    let next = later.stage(at(21), 1, [0.; 2], &[], |_| None);
    assert!((next.data.contacts[0].position_age[3] - 0.015).abs() < 1e-7);
}

#[test]
fn a_retried_frame_neither_duplicates_nor_ages_a_contact() {
    let old = Bank::default();
    let record = || old.stage(at(23), 1, [2., 3.], &[stone(20)], |_| Some(7.));
    let lost = record();
    let committed = record();
    assert_eq!(committed.count, 1);
    let at = committed.data.contacts[0].position_age;
    assert_eq!(at, lost.data.contacts[0].position_age);
    assert_eq!(&at[..3], &[1., 7., 3.]);
    assert!((at[3] - 0.05).abs() < 1e-6);
}

#[test]
fn capture_holds_the_wet_endpoint_and_time_changes_forget_it() {
    let initial = Bank::default();
    let missed = initial.stage(at(20), 1, [0.; 2], &[stone(19)], |_| None);
    assert_eq!(missed.count, 0);
    let seen = initial.stage(at(20), 1, [0.; 2], &[stone(19)], |_| Some(7.));
    let next = |time, generation| seen.stage(time, generation, [0.; 2], &[], |_| None).count;
    let retained = seen.stage(
        EffectTime {
            capture: true,
            ..at(22)
        },
        1,
        [0.; 2],
        &[stone(22)],
        |_| Some(6.),
    );
    assert_eq!(retained.count, 1);
    assert_eq!(retained.ticks[0], 19);
    assert_eq!(next(at(71), 1), 1);
    assert_eq!(next(at(74), 1), 0);
    assert_eq!(next(at(19), 1), 0);
    assert_eq!(next(at(22), 2), 0);
    assert_eq!(
        next(
            EffectTime {
                timeline: 2,
                ..at(22)
            },
            1
        ),
        0
    );
}

#[test]
fn overload_keeps_the_latest_wet_strikes() {
    let hits = (0..23).map(stone).collect::<Vec<_>>();
    let bank = Bank::default().stage(at(23), 1, [0.; 2], &hits, |_| Some(1.));
    assert_eq!(bank.count, IMPACT_LIMIT);
    assert_eq!(bank.ticks[0], 22);
    assert_eq!(bank.ticks[IMPACT_LIMIT - 1], 23 - IMPACT_LIMIT as u64);
}
