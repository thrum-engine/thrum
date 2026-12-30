use thrum_test_support::Scratch;

use crate::{TestGame, prelude::*};

#[derive(LocalActions)]
struct Menu {
    #[bind(Key::Escape)]
    close: Button,
    #[bind(Key::R)]
    remap: Button,
}

#[derive(Settings)]
struct View {
    #[toggle(default = true)]
    shake: bool,
}

/// The game as the Mac and the iPhone open it, on the folder they keep a player's choices in.
fn opened(folder: &std::path::Path) -> TestGame {
    let mut game = Game::new("Remapped")
        .local_options::<View>()
        .scene(|scene: &mut Scene| {
            scene.each_frame(
                |menu: MyInput<'_, Menu>,
                 mut bindings: Bindings<'_>,
                 mut closed: Screen<'_, u32>,
                 mut ui: Ui<'_>| {
                    if menu.remap.pressed {
                        bindings.rebind(Menu::CLOSE, Key::Q);
                    }
                    *closed += u32::from(menu.close.pressed);
                    ui.text(format!("closed {}", *closed));
                },
            );
        })
        .test()
        .expect("test fixture");
    game.use_choices_in(folder).expect("test fixture");
    game
}

fn tap(game: &mut TestGame, key: Key) {
    game.screen().key(key, true);
    game.screen().key(key, false);
    game.screen().advance(seconds(0.01)).expect("test fixture");
    game.screen().picture(true).expect("test fixture");
}

fn closes(game: &mut TestGame, key: Key) -> bool {
    let count = |game: &mut TestGame| {
        (0..9).find(|count| game.screen().has_text(&format!("closed {count}")))
    };
    let before = count(game);
    tap(game, key);
    count(game) != before
}

#[cfg(all(feature = "dev", panic = "unwind"))]
#[test]
fn a_rejected_callback_cannot_replace_the_bindings_that_survive_a_restart() -> Result {
    fn choose(mut bindings: Bindings<'_>) {
        bindings.rebind(Menu::CLOSE, Key::Q);
    }

    fn fail(mut bindings: Bindings<'_>) {
        bindings.reset();
        bindings.rebind(Menu::CLOSE, Key::W);
        assert!(std::hint::black_box(false), "reject this edit");
    }

    let folder = Scratch::new("refused-control");
    let mut game = Game::new("Remapped")
        .scene(|scene: &mut Scene| scene.each_frame((choose, fail)))
        .test()?;
    game.use_choices_in(folder.path())?;
    game.screens.active_mut().primary_mut().left_out = Some(Vec::new());
    game.draw_sample(0.01, Some(1.0), None)?;
    assert!(game.screens.active().primary().stopped.is_some());
    drop(game);

    let mut restored = opened(folder.path());
    assert_eq!(
        [closes(&mut restored, Key::Q), closes(&mut restored, Key::W)],
        [true, false]
    );
    Ok(())
}

#[cfg(all(feature = "dev", panic = "unwind"))]
#[test]
fn a_rejected_callback_cannot_replace_the_local_choice_that_survives_a_restart() -> Result {
    fn choose(mut view: Screen<'_, View>) {
        view.shake = false;
    }

    fn fail(mut view: Screen<'_, View>) {
        view.shake = true;
        assert!(std::hint::black_box(false), "reject this edit");
    }

    let folder = Scratch::new("refused-choice");
    let mut game = Game::new("Remapped")
        .local_options::<View>()
        .scene(|scene: &mut Scene| scene.each_frame((choose, fail)))
        .test()?;
    game.use_choices_in(folder.path())?;
    game.screens.active_mut().primary_mut().left_out = Some(Vec::new());
    game.draw_sample(0.01, Some(1.0), None)?;
    assert!(game.screens.active().primary().stopped.is_some());
    drop(game);

    let mut restored = opened(folder.path());
    let panel = restored.screen().settings_panel()?;
    assert_eq!(panel.value("view.shake"), Some(false.into()));
    Ok(())
}

#[cfg(all(feature = "dev", panic = "unwind"))]
#[test]
fn a_rejected_callback_cannot_add_a_pulse_to_the_players_pad() -> Result {
    fn land(mut rumble: Rumble<'_>) {
        rumble.pulse(0.25, 0.125);
    }
    fn fail(mut rumble: Rumble<'_>) {
        rumble.pulse(1.0, 0.5);
        assert!(std::hint::black_box(false), "reject this pulse");
    }
    let mut game = Game::new("Landing")
        .scene(|scene: &mut Scene| scene.each_frame((land, fail)))
        .test()?;
    game.screen().pad_connected(true);
    game.screens.active_mut().primary_mut().left_out = Some(Vec::new());
    game.draw_sample(0.01, Some(1.0), None)?;
    assert!(game.screens.active().primary().stopped.is_some());
    assert_eq!(
        game.screen().rumbles(),
        [crate::RumblePulse {
            strength: 0.25,
            seconds: 0.125
        }]
    );
    Ok(())
}

#[cfg(all(feature = "dev", panic = "unwind"))]
#[test]
fn a_rejected_callback_cannot_add_a_pulse_to_a_friends_pad() -> Result {
    fn pawn() -> impl Spawn {
        (Transform2d::ORIGIN,)
    }
    fn land(seats: LocalSeats<'_>, mut rumble: Rumble<'_>) {
        if let Some(friend) = seats.iter().nth(1) {
            rumble.of(friend.player()).pulse(0.5, 0.125);
        }
    }
    fn fail(seats: LocalSeats<'_>, mut rumble: Rumble<'_>) {
        if let Some(friend) = seats.iter().nth(1) {
            rumble.of(friend.player()).pulse(1.0, 0.5);
            assert!(std::hint::black_box(false), "reject this pulse");
        }
    }

    let mut game = Game::new("Friends")
        .local_players(LocalPlayers::up_to(2))
        .scene(|scene: &mut Scene| {
            scene.players().spawn(pawn);
            scene.each_frame((land, fail));
        })
        .test()?;
    game.screens.active_mut().primary_mut().left_out = Some(Vec::new());
    let first = game.plug_in_pad();
    game.pad(first).press(Pad::SOUTH);
    game.step()?;
    game.screen().advance(seconds(0.016))?;
    let second = game.plug_in_pad();
    for button in [Pad::START, Pad::SOUTH] {
        game.pad(second).press(button);
        game.step()?;
        game.screen().advance(seconds(0.016))?;
        if game.screens.active().primary().stopped.is_some() {
            break;
        }
    }
    assert!(game.screens.active().primary().stopped.is_some());
    assert_eq!(game.pad(first).rumbles(), []);
    assert_eq!(
        game.pad(second).rumbles(),
        [crate::RumblePulse {
            strength: 0.5,
            seconds: 0.125
        }]
    );
    Ok(())
}

#[test]
fn remapped_controls_and_settings_survive_a_restart() {
    let folder = Scratch::new("choices");
    let mut game = opened(folder.path());
    assert!(!closes(&mut game, Key::Q));
    tap(&mut game, Key::R);
    game.screen().edit_setting("view.shake", false).unwrap();
    drop(game);
    let mut game = opened(folder.path());
    assert!(closes(&mut game, Key::Q));
    assert!(!closes(&mut game, Key::Escape));
    let panel = game.screen().settings_panel().unwrap();
    assert_eq!(panel.value("view.shake"), Some(false.into()));
}

#[test]
fn bindings_that_cannot_be_read_are_kept_beside_the_new_ones() {
    let folder = Scratch::new("bad-bindings");
    std::fs::write(folder.join("bindings.json"), "{\"fields\": [").unwrap();
    let mut game = opened(folder.path());
    assert!(closes(&mut game, Key::Escape));
    let said = game.screen().diagnostics().join("\n");
    assert_eq!(said.matches("T0315: controls").count(), 1, "{said}");
    tap(&mut game, Key::R);
    drop(game);
    let kept = std::fs::read_to_string(folder.join("bindings.unreadable.json")).unwrap();
    assert_eq!(kept, "{\"fields\": [");
    assert!(closes(&mut opened(folder.path()), Key::Q));
}
