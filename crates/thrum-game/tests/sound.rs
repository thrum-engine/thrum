//! Sound choices and stored mix settings are screen values even without an audio output.

use std::sync::{Arc, Mutex};

use thrum::prelude::*;
use thrum_test_support::Scratch;

pub(super) const BEEP: SoundAsset = SoundAsset::new("sounds/beep");
pub(super) const TICK: SoundAsset = SoundAsset::new("sounds/tick");
pub(super) const HUM: SoundAsset = SoundAsset::new("sounds/hum");
pub(super) const NIGHT: MusicAsset = MusicAsset::new("music/night", &[]);

pub(super) fn mixed(probe: Arc<Mutex<Option<f32>>>) -> Game {
    Game::new("Mixed").scene(move |scene: &mut Scene| {
        let probe = Arc::clone(&probe);
        scene.each_frame(
            move |mut mix: Screen<'_, Mix>, mut music: Screen<'_, Music>| {
                music.track = NIGHT;
                let level = probe.lock().expect("the test game").take();
                if let Some(level) = level {
                    mix.music = level;
                }
            },
        );
    })
}

pub(super) fn level(game: &mut thrum::TestGame, key: &str) -> f32 {
    match game
        .screen()
        .settings_panel()
        .expect("the test game")
        .value(key)
    {
        Some(thrum::__derive::SettingValue::Number(value)) => value,
        value => panic!("{key}: {value:?}"),
    }
}

#[test]
fn mix_starts_at_its_defaults_with_empty_storage() {
    let scratch = Scratch::new("sdk-sound-mix-empty");
    let mut game = mixed(Arc::default())
        .test_setup()
        .settings_file(scratch.join("settings.json"))
        .start()
        .unwrap();
    assert_eq!(level(&mut game, "mix.master"), 1.0);
    assert_eq!(level(&mut game, "mix.music"), 0.8);
    assert_eq!(level(&mut game, "mix.effects"), 1.0);
}

#[test]
fn the_compiler_keeps_the_mix_out_of_rules() {
    let output = super::support::check_game(
        r#"
        use thrum::prelude::*;
        fn main() {
            let _ = Game::new("Room").scene(|scene: &mut Scene| {
                scene.rules(|_: Screen<'_, Mix>| {});
            });
        }
    "#,
    );
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(diagnostic.contains("Screen"), "{diagnostic}");
}

#[test]
fn takes_never_repeat_twice_running_and_each_line_keeps_its_own() -> Result {
    const TAKES: [SoundAsset; 3] = [BEEP, TICK, HUM];
    let mut game = Game::new("Steps")
        .scene(|scene: &mut Scene| {
            scene.each_frame(|mut audio: Audio<'_>| {
                for _ in 0..60 {
                    audio.play_any(&TAKES);
                    audio.play_any(&TAKES[..2]);
                    audio.play_any(&[TICK]);
                }
            });
        })
        .test()?;
    game.screen().advance(seconds(0.1))?;
    let sounds = game.screen().sounds();
    // The three lines of a round, in order.
    let line = |first: usize| -> Vec<_> {
        let mine = sounds.iter().skip(first).step_by(3);
        mine.map(|play| play.sound).collect()
    };
    for (first, takes) in [(0, 3), (1, 2)] {
        let order = line(first);
        assert_eq!(order.len(), 60);
        assert!(order.windows(2).all(|pair| pair[0] != pair[1]), "{order:?}");
        assert!(TAKES[..takes].iter().all(|take| order.contains(take)));
    }
    assert_eq!(line(2), [TICK; 60]);
    Ok(())
}

#[test]
fn sound_layers_hold_the_edges_and_keep_only_adjacent_bands() -> Result {
    let mut game = Game::new("Bank")
        .scene(|scene: &mut Scene| {
            scene.each_frame(|mut audio: Audio<'_>| {
                for (id, value) in [(0, -1.0), (1, 150.0), (2, 200.0), (3, 900.0), (4, f32::NAN)] {
                    let layer = SoundLayer::new("drive")
                        .source(id)
                        .volume(0.6)
                        .muffled(0.2)
                        .at(vec2(1, 2))
                        .radius(9.);
                    audio.pitched_blend(layer, value, &[(100., HUM), (200., BEEP), (400., TICK)]);
                }
                audio.blend("wind", 0.3, &[(0., HUM), (1., BEEP)]);
                audio.layer("wind", TICK);
            });
        })
        .test()?;
    let mut screen = game.screen();
    screen.advance(seconds(0.02))?;
    assert!(screen.sounds().is_empty() && screen.sounding().is_empty());
    let drive = screen.sound_layer("drive", 1);
    assert_eq!(drive.len(), 2);
    assert_eq!((drive[0].sound, drive[1].sound), (HUM, BEEP));
    assert!((drive[0].volume.powi(2) + drive[1].volume.powi(2) - 0.36).abs() < 1e-6);
    for (band, pitch) in drive.iter().zip([1.5, 0.75]) {
        assert!((band.pitch - pitch).abs() < 1e-6);
        assert_eq!(band.at, Some(vec2(1, 2)));
        assert!((band.radius - 9.).abs() < 1e-6 && (band.muffle - 0.2).abs() < 1e-6);
    }
    for (id, clip, pitch) in [(0, HUM, 0.5), (2, BEEP, 1.), (3, TICK, 2.), (4, HUM, 1.)] {
        let bands = screen.sound_layer("drive", id);
        assert_eq!(bands.len(), 1);
        assert_eq!(bands[0].sound, clip);
        assert!((bands[0].pitch - pitch).abs() < 1e-6);
    }
    let wind = screen.sound_layer("wind", 0);
    assert_eq!(wind.len(), 1);
    assert_eq!(wind[0].sound, TICK);
    Ok(())
}

#[test]
fn sound_layers_smooth_at_the_same_rate_and_shift_in_the_direction_of_travel() -> Result {
    let run = |pictures: u32| -> Result<f32> {
        let mut game = Game::new("Flyby")
            .scene(|scene: &mut Scene| {
                scene.each_frame(
                    |mut audio: Audio<'_>,
                     frame: Frame<'_>,
                     mut level: Screen<'_, SoundEnvelope>| {
                        let loud = level.follow(1., seconds(0.1), seconds(0.4), frame);
                        audio.layer(SoundLayer::new("fly").volume(loud).doppler(34.3), HUM);
                        audio.layer(SoundLayer::new("away").doppler(-34.3), HUM);
                    },
                );
            })
            .test()?;
        for _ in 0..pictures {
            game.screen().advance(seconds(0.1 / f64::from(pictures)))?;
        }
        let fly = game.screen().sound_layer("fly", 0)[0];
        assert!((fly.pitch - 1. / 0.9).abs() < 0.0001);
        assert!(game.screen().sound_layer("away", 0)[0].pitch < 1.);
        Ok(fly.volume)
    };
    for frames in [1, 6, 12] {
        assert!((run(frames)? - 0.9).abs() < 0.001);
    }
    Ok(())
}

#[test]
fn a_contact_burst_uses_one_take_per_source_without_consuming_the_next_choice() -> Result {
    let run = |repeat: usize| -> Result<Vec<(SoundAsset, f32)>> {
        let mut game = Game::new("Bump")
            .scene(move |scene: &mut Scene| {
                scene.each_frame(move |mut audio: Audio<'_>| {
                    for car in [4, 42] {
                        for _ in 0..repeat {
                            audio
                                .play_any(&[TICK, BEEP])
                                .cooldown_for(car, seconds(0.1))
                                .pitch_between(0.9, 1.1);
                        }
                    }
                    // A different line and a zero interval never block the contact.
                    audio.play(HUM).cooldown(seconds(0));
                });
            })
            .test()?;
        let mut all = Vec::new();
        let mut screen = game.screen();
        for (dt, hits) in [(0.01, 2), (0.04, 0), (0.06, 2)] {
            screen.advance(seconds(dt))?;
            let played = screen.sounds();
            assert_eq!(played.len(), hits + 1);
            let dropped = screen.unheard();
            assert_eq!(dropped.len(), repeat * 2 - hits);
            assert!(dropped.iter().all(|p| p.why == Unheard::CoolingDown));
            all.extend(played.into_iter().map(|p| (p.sound, p.pitch)));
        }
        Ok(all)
    };
    assert_eq!(run(1)?, run(5)?);
    Ok(())
}

#[test]
fn the_same_cue_shares_variation_and_cooldowns_across_sites_but_not_gates_across_sources() -> Result
{
    const WALK: SoundCue = SoundCue::any("steps", &[BEEP, TICK])
        .cooldown(Seconds::lit(0.1))
        .volume(0.36)
        .pitch_between(0.9, 1.1);
    let mut game = Game::new("Hall")
        .scene(|s: &mut Scene| {
            s.each_frame(|mut audio: Audio<'_>| {
                audio.cue(WALK.source(5)).at(vec2(1, 0));
                audio.cue(WALK.source(5)).volume(0.6);
                audio.cue(WALK.source(6)).pitch(1.3).volume(0.2);
            });
        })
        .test()?;
    let mut screen = game.screen();
    for dt in [0.01, 0.1, 0.1] {
        screen.advance(seconds(dt))?;
        let plays = screen.sounds();
        assert_eq!(plays.len(), 2);
        assert_ne!(plays[0].sound, plays[1].sound);
        assert_eq!(plays[0].cue, Some(("steps", 5)));
        assert_eq!(plays[1].cue, Some(("steps", 6)));
        assert_eq!(plays[0].volume, 0.36);
        assert!((0.9..=1.1).contains(&plays[0].pitch));
        assert_eq!(plays[1].pitch, 1.3);
        assert_eq!(plays[1].volume, 0.2);
        let dropped = screen.unheard();
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].why, Unheard::CoolingDown);
    }
    Ok(())
}

#[test]
fn a_cue_avoids_the_last_take_across_reordered_and_overlapping_banks() -> Result {
    let mut game = Game::new("Bridge")
        .scene(|s: &mut Scene| {
            s.each_frame(|mut audio: Audio<'_>| {
                audio.cue(SoundCue::any("steps", &[BEEP, TICK]));
                audio.cue(SoundCue::any("steps", &[TICK, BEEP]));
                audio.cue(SoundCue::any("steps", &[BEEP, TICK, BEEP]));
                audio.cue(SoundCue::any("knock", &[HUM, HUM]));
                audio.cue(SoundCue::new("gravel", BEEP));
                audio.cue(SoundCue::any("gravel", &[BEEP, TICK]));
            });
        })
        .test()?;
    let mut screen = game.screen();
    for _ in 0..5 {
        screen.advance(seconds(0.1))?;
        let plays = screen.sounds();
        assert_eq!(plays.len(), 6);
        assert_ne!(plays[0].sound, plays[1].sound);
        assert_ne!(plays[1].sound, plays[2].sound);
        assert_eq!(plays[3].sound, HUM);
        assert_eq!(plays[4].sound, BEEP);
        assert_eq!(plays[5].sound, TICK);
    }
    Ok(())
}

#[test]
fn scatter_keeps_its_tempo_on_displays_with_different_refresh_rates() -> Result {
    for rate in [24, 60, 120] {
        let mut game = Game::new("Clock")
            .scene(|s: &mut Scene| {
                s.each_frame(|mut audio: Audio<'_>| {
                    audio.scatter(SoundCue::new("ticks", TICK), seconds(0.1), seconds(0.1));
                });
            })
            .test()?;
        let mut screen = game.screen();
        screen.advance(seconds(0.01))?;
        let mut total = 0;
        for _ in 0..2 * rate {
            screen.advance(seconds(1.0 / f64::from(rate)))?;
            total += screen.sounds().len();
        }
        assert_eq!(total, 20, "at {rate} Hz");
    }
    Ok(())
}

#[test]
fn scatter_waits_holds_through_pause_and_forgets_a_series_which_stops() -> Result {
    const DROP: SoundCue = SoundCue::new("drops", BEEP);
    let mut game = Game::new("Grotto")
        .scene(|s: &mut Scene| {
            s.each_frame(|mut audio: Audio<'_>, mut calls: Screen<'_, u32>| {
                *calls += 1;
                if *calls != 6 {
                    for _ in 0..2 {
                        audio
                            .scatter(DROP, seconds(0.1), seconds(0.1))
                            .around([2., 3., 1.], 2.);
                    }
                }
            });
        })
        .test()?;
    let picture = |game: &mut thrum::TestGame, dt: f64, expected: usize| -> Result {
        let mut screen = game.screen();
        screen.advance(seconds(dt))?;
        let plays = screen.sounds();
        assert_eq!(plays.len(), expected, "after {dt} s {plays:?}");
        assert_eq!(screen.unheard(), Vec::<thrum::UnheardSound>::new());
        for p in plays {
            let at = p.at3d.unwrap();
            assert_eq!(at.y, num(3.));
            assert!(vec2(at.x, at.z).distance(vec2(2, 1)) <= num(2.001));
        }
        Ok(())
    };
    picture(&mut game, 0.01, 0)?;
    picture(&mut game, 0.04, 0)?;
    game.pause();
    game.step()?;
    picture(&mut game, 0.6, 0)?;
    game.unpause();
    game.step()?;
    picture(&mut game, 0.06, 1)?;
    picture(&mut game, 1., 1)?;
    picture(&mut game, 0.2, 0)?;
    picture(&mut game, 0.3, 0)?;
    picture(&mut game, 0.1, 1)?;
    Ok(())
}

#[test]
fn ambient_clocks_are_independent_of_unrelated_events_and_spread_is_flat_in_two_dimensions()
-> Result {
    const BIRD: SoundCue = SoundCue::any("birds", &[BEEP, TICK]);
    let run = |footsteps: bool| -> Result<Vec<(usize, u64)>> {
        let mut game = Game::new("Garden")
            .scene(move |s: &mut Scene| {
                s.each_frame(move |mut audio: Audio<'_>| {
                    if footsteps {
                        audio.play_any(&[TICK, HUM]).pitch_between(0.9, 1.1);
                    }
                    for n in 0..2 {
                        audio
                            .scatter(BIRD.source(n), seconds(0.12), seconds(0.38))
                            .around(vec2(-1, 2), 1.5);
                    }
                });
            })
            .test()?;
        let mut screen = game.screen();
        let mut when = Vec::new();
        for index in 0..100 {
            screen.advance(seconds(0.03))?;
            for play in screen.sounds() {
                let Some(("birds", source)) = play.cue else {
                    continue;
                };
                let point = play.at.unwrap();
                assert!(play.at3d.is_none());
                let d = point.distance(vec2(-1, 2));
                assert!(d > Num::ZERO && d <= num(1.501));
                when.push((index, source));
            }
        }
        Ok(when)
    };
    let both = run(false)?;
    assert_eq!(both, run(true)?);
    let times = |n| {
        both.iter()
            .filter_map(|&(frame, source)| (source == n).then_some(frame))
            .collect::<Vec<_>>()
    };
    assert_ne!(times(0), times(1));
    for n in 0..2 {
        let calls = times(n);
        assert!((7..=24).contains(&calls.len()));
        assert!(calls.windows(2).all(|w| (4..=13).contains(&(w[1] - w[0]))));
    }
    Ok(())
}

#[test]
fn sound_zones_blend_by_world_distance_outside_walls_and_around_corners() {
    let circle = SoundZone::around(vec2(0, 0), 3.).fade(8.);
    assert_eq!(circle.weight(vec2(3, 0)), 1.);
    assert_eq!(circle.weight(vec2(-5, 0)), 0.84375);
    assert_eq!(circle.weight(vec2(7, 0)), 0.5);
    assert_eq!(circle.weight(vec2(11, 0)), 0.);
    let room = SoundZone::from_corners([2., 3., 1.], [-2., 0., -1.]).fade(10.);
    assert_eq!(room.weight(vec3(2, 3, 1)), 1.);
    assert_eq!(room.weight([5., 3., 5.]), 0.5);
    assert_eq!(room.weight([0., -5., 0.]), 0.5);
    assert_eq!(room.fade(0.).weight([0., -0.1, 0.]), 0.);
    assert_eq!(
        SoundZone::around(vec2(0, 0), f32::NAN).weight(vec2(0, 0)),
        0.
    );
}
