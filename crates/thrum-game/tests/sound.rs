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
