//! Only admitted input and output belonging to this branch survive a tick.

use crate::{RulesModule, input::command::Message, prelude::*};
use std::sync::Arc;

#[derive(Command)]
struct Mark;

#[derive(Save, Default)]
struct Score(u32);

const SLOT: Slot = Slot::new("points");

fn score(mut points: ResMut<'_, Score>, mut commands: Commands<'_, Mark>) {
    points.0 += 1 + u32::from(commands.read().next().is_some());
}

fn arena() -> Game {
    Game::new("Arena")
        .add(RulesModule::declared(
            module_path!(),
            "crate::game::session_tests",
            Some("session"),
            None,
            (None, None, "thrum", None),
        ))
        .saved::<Score>(SLOT)
        .scene(|scene: &mut Scene| scene.rules(score))
}

fn mark(player: Player) -> Message {
    use crate::input::command::{CommandReader, CommandReaders};
    CommandReaders::compile([("score", &CommandReader::of::<Mark>())])
        .unwrap()
        .message(player, Mark)
        .unwrap()
}

#[test]
fn scaling_unattached_pictures_only_settles_the_body() -> Result {
    fn grow(mut poses: Query<'_, &mut Transform2d>) {
        for pose in &mut poses {
            pose.scale = num(2.0);
        }
    }

    let mut game = Game::new("One body")
        .scene(|scene: &mut Scene| {
            scene.on_enter(|mut entities: Entities<'_>| {
                entities.spawn((
                    Transform2d::at(0, 0),
                    Collider2d::rect(1, 1),
                    Body2d::dynamic(),
                ));
                for _ in 0..64 {
                    entities.spawn((Transform2d::at(2, 0),));
                }
            });
            scene.rules((grow, physics::step));
        })
        .test()?;
    let before = game.session.world().candidate().shapes.settled_rows();
    game.step()?;
    let after = game.session.world().candidate().shapes.settled_rows();
    assert_eq!(after - before, 1);
    let entity = game.single::<With<Body2d>>()?;
    assert_eq!(game.get::<Body2d>(entity)?.mass_now(), num(4.0));
    Ok(())
}

#[test]
fn the_pause_bound_is_admitted_before_the_commit() -> Result {
    for count in [64, 65] {
        let mut game = arena().test()?;
        game.start_recording()?;
        for _ in 0..count {
            game.pause();
        }
        let before = game.digest();
        let attempt = game.step();
        if count == 65 {
            assert!(attempt.is_err());
            assert_eq!(game.committed_tick(), 0);
            assert_eq!(game.digest(), before);
            game.step()?;
        } else {
            attempt?;
        }
        let recorded = game.finish_recording().unwrap();
        assert_eq!(arena().play_run(recorded)?.digest(), game.digest());
    }
    Ok(())
}

#[test]
fn departure_retires_test_and_screen_commands_together() -> Result {
    let mut game = arena().test()?;
    game.start_recording()?;
    let mut here = Player::FIRST;
    for _ in 0..2 {
        assert_eq!(game.send(Mark), Delivery::Queued);
        game.screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox
            .get_mut()
            .push_back(mark(here));
        let before = game.resource::<Score>()?.0;
        game.leave(here);
        let next = game.join()?;
        assert_ne!(here, next);
        game.step()?;
        assert_eq!(game.resource::<Score>()?.0, before + 1);
        assert_eq!(game.first_here(), next);
        here = next;
    }
    let recorded = game.finish_recording().unwrap();
    assert_eq!(arena().play_run(recorded)?.digest(), game.digest());
    Ok(())
}

#[test]
fn a_departed_sender_cannot_block_a_live_sender() -> Result {
    let mut game = arena().test()?;
    let here = game.join()?;
    game.step()?;
    game.screens
        .active_mut()
        .primary_mut()
        .submission
        .outbox
        .get_mut()
        .extend([mark(Player::FIRST), mark(here)]);
    game.leave(Player::FIRST);
    game.step()?;
    assert_eq!(game.resource::<Score>()?.0, 3);
    assert!(
        game.screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox
            .get_mut()
            .is_empty()
    );
    Ok(())
}

#[test]
fn the_same_pausing_modal_stops_the_restored_branch_at_once() -> Result {
    let arena = || {
        Game::new("Break")
            .scene(|scene: &mut Scene| {
                scene.each_frame(|mut ui: Ui<'_>, pause: Pause<'_>| {
                    ui.modal("Pause", |ui| {
                        ui.text(if pause.is_on() { "Stopped" } else { "Running" });
                    })
                    .pausing();
                });
            })
            .test()
    };
    let stopped = |game: &mut crate::TestGame| -> Result<bool> {
        game.screen().picture(true)?;
        game.step()?;
        Ok(game
            .screen()
            .texts()
            .iter()
            .any(|label| label.text == "Stopped"))
    };
    let mut branch = arena()?;
    branch.step_ticks(6)?;
    branch.screen().picture(true)?;
    branch.step()?;
    // Inspecting the interface here would acknowledge the old hold before the rewind.
    branch.rewind(5)?;
    let mut fresh = arena()?;
    fresh.step_ticks(branch.committed_tick())?;
    assert!(stopped(&mut fresh)?);
    assert!(stopped(&mut branch)?);
    Ok(())
}

#[test]
fn rewind_clears_the_kick_and_shake_from_both_local_cameras() -> Result {
    let mut game = Game::new("Split")
        .look(Look::plain())
        .local_players(LocalPlayers::up_to(2))
        .scene(|scene: &mut Scene| {
            scene.players().spawn(|| (Transform3d::ORIGIN,));
            scene.split(Split::per_player());
            scene.camera(Camera3d::looking_at([0.0, 0.0, 5.0], [0.0; 3]));
            // Trigger both effects for just the long picture.
            scene.each_frame(|mut camera: Screen<'_, Camera3d>, frame: Frame<'_>| {
                if frame.dt() >= 0.03 {
                    camera.kick(Kick::back(1.0));
                    camera.shake(0.7);
                }
            });
        })
        .test()?;
    for down in [true, false] {
        game.screen().key(Key::D, down);
        game.step()?;
        game.screen().advance(seconds(0.016))?;
    }
    let pad = game.plug_in_pad();
    for button in [Pad::START, Pad::SOUTH] {
        game.pad(pad).press(button);
        game.step()?;
        game.screen().advance(seconds(0.016))?;
    }
    assert_eq!(game.players().count(), 2);
    game.step_ticks(2)?;
    let before = game.digest();
    game.step()?;
    game.screen().advance(seconds(0.016))?;
    assert_eq!(game.screens.active().viewers().len(), 2);
    let eyes = |game: &crate::TestGame| {
        game.screens
            .active()
            .viewers()
            .iter()
            .map(|screen| screen.view3d.expect("picture").eye)
            .collect::<Vec<_>>()
    };
    game.screen().advance(seconds(0.032))?;
    game.screen().advance(seconds(0.016))?;
    let kicked = eyes(&game);
    assert!(
        kicked
            .iter()
            .all(|[x, y, z]| (*z - 5.0).abs() > 0.01 && x.abs() + y.abs() > 0.001),
        "{kicked:?}"
    );
    game.rewind(1)?;
    assert_eq!(game.digest(), before);
    game.screen().advance(seconds(0.016))?;
    let restored = eyes(&game);
    assert_eq!(restored.len(), 2);
    assert!(
        restored
            .iter()
            .all(|[x, y, z]| (*z - 5.0).abs() < 0.001 && x.abs() + y.abs() < 0.001),
        "{restored:?}"
    );
    Ok(())
}

#[test]
fn branch_change_discards_every_viewers_requests_but_keeps_permissions() -> Result {
    let mut game = arena().test()?;
    let screens = game.screens.active_mut();
    screens.add_viewer(crate::frame::ViewerScreen::default());
    for screen in screens.viewers_mut() {
        let interface = screen.interface.get_mut();
        interface.owns_pause = true;
        interface.asked_hold = Some((true, 6));
        let submission = &mut screen.submission;
        submission.outbox.get_mut().push_back(mark(Player::FIRST));
        submission.outbox_closed = true;
        submission.requested_pause.set(Some(true));
        #[cfg(feature = "multiplayer")]
        {
            submission.match_saves.role = crate::save::params::ScreenSaveRole::Guest;
        }
    }
    screens.discard_branch_requests();
    assert_eq!(screens.viewers().len(), 2);
    for screen in screens.viewers() {
        assert!(screen.interface.borrow().owns_pause);
        assert!(screen.interface.borrow().asked_hold.is_none());
        assert!(screen.submission.outbox.borrow().is_empty());
        assert!(screen.submission.requested_pause.get().is_none());
        assert!(screen.submission.outbox_closed);
        #[cfg(feature = "multiplayer")]
        assert!(screen.submission.match_saves.denied());
    }
    Ok(())
}

#[test]
fn rewind_disposes_of_uncommitted_requests() -> Result {
    let mut game = arena().test()?;
    game.step_ticks(2)?;
    game.screens
        .active_mut()
        .primary_mut()
        .submission
        .outbox
        .get_mut()
        .push_back(mark(Player::FIRST));
    game.session
        .controls_mut()
        .inputs
        .settings
        .push(Arc::new(Score(88)));
    game.rewind(1)?;
    assert!(game.session.controls().inputs.settings.is_empty());
    assert!(
        game.screens
            .active_mut()
            .primary_mut()
            .submission
            .outbox
            .get_mut()
            .is_empty()
    );
    game.step()?;
    assert_eq!(game.resource::<Score>()?.0, 2);
    Ok(())
}

#[test]
fn a_direct_command_follows_the_player_who_took_the_seat() -> Result {
    let mut game = arena().test()?;
    game.start_recording()?;
    let mut here = Player::FIRST;
    for _ in 0..2 {
        game.leave(here);
        let next = game.join()?;
        assert_ne!(next, here);
        game.step()?;
        assert_eq!(game.first_here(), next);
        let before = game.resource::<Score>()?.0;
        assert_eq!(game.send(Mark), Delivery::Queued);
        game.step()?;
        assert_eq!(game.resource::<Score>()?.0, before + 2);
        game.step()?;
        assert_eq!(game.resource::<Score>()?.0, before + 3);
        here = next;
    }
    let recorded = game.finish_recording().unwrap();
    assert_eq!(arena().play_run(recorded)?.digest(), game.digest());
    Ok(())
}

#[test]
fn replay_next_restores_the_seat_even_if_its_index_was_reused() -> Result {
    let mut game = arena().test()?;
    game.leave(Player::FIRST);
    let next = game.join()?;
    assert_ne!(next, Player::FIRST);
    game.step()?;
    assert_eq!(game.first_here(), next);
    game.rewind(1)?;
    assert_eq!(game.first_here(), Player::FIRST);
    assert!(game.replay_next()?);
    assert_eq!(game.first_here(), next);
    Ok(())
}

#[test]
fn replay_next_restores_the_memory_slot() -> Result {
    let mut game = arena().test()?;
    game.step_ticks(3)?;
    assert_eq!(game.slot::<Score>(SLOT), Loaded::Ready(Score(3)));
    game.rewind(2)?;
    assert_eq!(game.slot::<Score>(SLOT), Loaded::Ready(Score(1)));
    assert!(game.replay_next()?);
    assert_eq!(game.slot::<Score>(SLOT), Loaded::Ready(Score(2)));
    Ok(())
}

#[test]
fn a_recording_splices_its_replayed_ticks_before_branching() -> Result {
    let mut game = arena().test()?;
    game.start_recording()?;
    game.step_ticks(4)?;
    game.rewind(3)?;
    assert!(game.replay_next()?);
    game.rewind(1)?;
    assert!(game.replay_next()?);
    assert!(game.replay_next()?);
    let _ = game.send(Mark);
    game.step()?;
    assert!(!game.replay_next()?);
    let recorded = game.finish_recording().unwrap();
    assert_eq!(
        recorded.digests().map(|(tick, _)| tick).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );
    assert_eq!(arena().play_run(recorded)?.digest(), game.digest());
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn preference_writes_report_without_a_save_type_or_another_picture() -> Result {
    use crate::{input::remap::Remap, save::file::KeptFile};
    let dir = thrum_test_support::Scratch::new("preference-failure");
    let path = dir.join("bindings.json");
    let mut game = Game::new("Choices").scene(|_: &mut Scene| {}).test()?;
    game.use_bindings(KeptFile::at(path.clone()).in_a_test());
    let tmp = dir.join(format!(".bindings.json-{}.tmp", std::process::id()));
    std::fs::create_dir(&tmp).unwrap();
    game.session
        .services()
        .bindings_store
        .write(&Remap::default());
    let report = game.step_report()?;
    assert_eq!(report.committed, 1);
    assert_eq!(report.output_warnings.len(), 1);
    let warning = &report.output_warnings[0];
    assert!(
        warning.contains("T0316: controls") && warning.contains("bindings.json"),
        "{warning}"
    );
    assert!(!path.exists());
    std::fs::remove_dir(&tmp).unwrap();
    game.session
        .services()
        .bindings_store
        .write(&Remap::default());
    assert!(path.is_file());
    assert_eq!(game.step_report()?.output_warnings, Vec::<String>::new());
    Ok(())
}

#[cfg(all(feature = "sound", not(target_arch = "wasm32")))]
#[test]
fn hearing_a_tick_cannot_hide_a_binding_warning_from_its_report() -> Result {
    let dir = thrum_test_support::Scratch::new("report-bindings");
    let path = dir.join("bindings.json");
    std::fs::write(&path, b"incomplete settings").unwrap();
    for listen in [false, true] {
        let mut game = arena().test()?;
        if listen {
            game.__listen_to(Vec::new())?;
        }
        game.use_bindings(crate::save::file::KeptFile::at(path.clone()).in_a_test());
        let warnings = game.step_report()?.output_warnings;
        let binding = |line: &&String| line.contains("T0315: controls");
        assert_eq!(
            warnings.iter().filter(binding).count(),
            1,
            "listening={listen}, warnings={warnings:?}"
        );
        assert_eq!(
            game.screen().diagnostics().iter().filter(binding).count(),
            1
        );
        assert_eq!(
            game.step_report()?
                .output_warnings
                .iter()
                .filter(binding)
                .count(),
            0
        );
        assert_eq!(
            game.screen().diagnostics().iter().filter(binding).count(),
            1
        );
    }
    Ok(())
}

#[cfg(feature = "sound")]
#[test]
fn a_missed_play_reaches_the_committed_report_and_diagnostics_once() -> Result {
    const MISSING: SoundAsset = SoundAsset::new("sounds/missing");
    let mut game = Game::new("Missing recording")
        .scene(|scene: &mut Scene| {
            scene.each_frame(|mut audio: Audio<'_>| {
                audio.play(MISSING);
            });
        })
        .test()?;
    game.__listen_to(Vec::new())?;
    let missed = |line: &&String| line.contains("its recording was not loaded yet");
    let report = game.step_report()?;
    assert_eq!(report.committed, 1);
    assert_eq!(report.output_warnings.iter().filter(missed).count(), 1);
    let next = game.step_report()?;
    assert_eq!(next.committed, 2);
    assert_eq!(next.output_warnings.iter().filter(missed).count(), 0);
    assert_eq!(game.screen().diagnostics().iter().filter(missed).count(), 1);
    Ok(())
}

#[cfg(feature = "sound")]
#[test]
fn a_failed_picture_cannot_make_a_committed_tick_look_refused() -> Result {
    let mut game = Game::new("Warning")
        .scene(|scene: &mut Scene| {
            scene
                .each_frame(|_: Frame<'_>| assert!(std::hint::black_box(false), "picture refused"));
        })
        .test()?;
    game.__listen_to(Vec::new())?;
    let outcome = game.step_report();
    assert_eq!(game.committed_tick(), 1);
    let report = outcome?;
    assert_eq!(report.committed, 1);
    assert!(
        report
            .output_warnings
            .iter()
            .any(|message| message.contains("picture refused"))
    );
    game.step()?;
    assert_eq!(game.committed_tick(), 2);
    Ok(())
}

#[derive(Event)]
struct Pulse(u64);

fn make_one(
    tick: Tick,
    mut entities: Entities<'_>,
    mut pulses: Emit<'_, Pulse>,
    mut saving: Saving<'_>,
) {
    entities.spawn(());
    pulses.send(Pulse(tick.number.0));
    saving.request::<Score>(SLOT);
}

#[test]
fn one_trip_keeps_successes_in_order_and_never_takes_a_guests_checkpoint() -> Result {
    use crate::run::input::AdmittedInput;
    let mut game = Game::new("One trip")
        .max_entities(2)
        .save(|| Score(0))
        .scene(|scene: &mut Scene| scene.rules(make_one))
        .test()?;
    let session = &mut game.session;
    let inputs = session.controls().inputs.clone();
    let input = || AdmittedInput::check(&inputs);
    let first = session.step(true)?;
    #[cfg(feature = "multiplayer")]
    session.join_match(true);
    let next = session.advance_admitted(input()?, false)?;
    assert_eq!(session.world().candidate().save_requests.len(), 1);
    let digest = session
        .world()
        .runtime()
        .world_digest(&session.world().authority().state, |_, _| {})
        .unwrap();
    assert!(session.advance_admitted(input()?, false).is_err());
    assert_eq!(session.world().runtime().endpoint(), next);
    assert_eq!(
        session
            .world()
            .runtime()
            .world_digest(&session.world().authority().state, |_, _| {})
            .unwrap(),
        digest
    );
    assert_eq!(session.outputs().pending(), 2);
    for (endpoint, saved) in [(first, true), (next, false)] {
        let record = session.outputs().take();
        assert_eq!(record.endpoint, endpoint);
        assert_eq!(record.digest.is_some(), saved);
        assert_eq!(record.published.is_some(), saved);
        assert_eq!(record.save_requests.len(), usize::from(saved));
        let pulses = record.fresh_emissions.read::<Pulse>();
        assert_eq!(pulses.len(), 1);
        assert_eq!(pulses[0].0, endpoint.tick());
        session.outputs().recycle(record);
    }
    assert_eq!(session.outputs().pending(), 0);
    Ok(())
}

#[derive(Save, Default)]
#[save(validate=verify_high)]
struct High(u32);

fn verify_high(value: &High) -> Result {
    if value.0 > 100 {
        return Err(Error::invalid("high", "at most 100"));
    }
    Ok(())
}

#[test]
fn an_unreadable_progress_change_leaves_the_last_openable_value() -> Result {
    fn raise(mut ranks: ResMut<'_, PerPlayer<High>>) {
        ranks.get_mut(Player::FIRST).unwrap().0 += 3;
    }
    let mut game = Game::new("Bound")
        .profile::<High>(SLOT)
        .scene(|scene: &mut Scene| scene.rules(raise))
        .test_setup()
        .with_profile(High(96))
        .start()?;
    game.step()?;
    let before = game.save_bytes(SLOT)?.unwrap();
    game.step()?;
    assert_eq!(game.profile::<High>(Player::FIRST)?.0, 102);
    assert_eq!(game.save_bytes(SLOT)?.unwrap(), before);
    assert_eq!(game.slot::<High>(SLOT), Loaded::Ready(High(99)));
    assert!(matches!(game.save_status(SLOT), SaveStatus::Failed(_)));
    Ok(())
}

#[test]
fn progress_owns_its_whole_portable_slot_and_resource() {
    let bad = Game::new("Duplicate")
        .saved::<Score>(SLOT)
        .profile::<High>(Slot::new("Points"))
        .scene(|_: &mut Scene| {})
        .test();
    assert!(
        bad.is_err(),
        "slot names share a case-insensitive namespace"
    );
    let shadow = Game::new("Shadow")
        .saved::<Score>(SLOT)
        .scene(|scene: &mut Scene| scene.resource(Score(7)))
        .test();
    assert!(
        shadow.is_err(),
        "a scene cannot replace persistent progress"
    );
    let profile = Game::new("Profile")
        .profile::<High>(SLOT)
        .scene(|scene: &mut Scene| scene.resource(PerPlayer::<High>::default()))
        .test();
    assert!(profile.is_err(), "a scene cannot replace a player profile");
}

#[test]
fn checkpoints_cannot_replace_progress_even_with_different_case() -> Result {
    for slot in [SLOT, Slot::new("Points")] {
        let mut game = Game::new("Separate")
            .saved::<Score>(SLOT)
            .save(|| High(88))
            .scene(move |scene: &mut Scene| {
                scene.rules(move |mut saving: Saving<'_>| saving.request::<High>(slot));
            })
            .test_setup()
            .with_saved(Score(44))
            .start()?;
        game.step()?;
        assert_eq!(game.slot::<Score>(SLOT), Loaded::Ready(Score(44)));
        assert!(matches!(game.save_status(slot), SaveStatus::Failed(_)));
    }
    Ok(())
}

#[cfg(feature = "multiplayer")]
#[test]
fn a_reconnect_stay_cannot_occupy_a_public_slot() -> Result {
    use crate::game::multiplayer::service::STAY_SLOT;
    let slot = Slot::new("thrum-match-stay");
    let mut game = Game::new("Public")
        .saved::<Score>(slot)
        .scene(|_: &mut Scene| {})
        .test_setup()
        .with_saved(Score(6))
        .start()?;
    game.session
        .saves_mut()
        .storage
        .keep_bytes(STAY_SLOT, b"stay".to_vec());
    assert_eq!(game.slot::<Score>(slot), Loaded::Ready(Score(6)));
    assert_eq!(
        game.session
            .saves()
            .storage
            .slot_bytes(STAY_SLOT)?
            .unwrap()
            .0,
        b"stay"
    );
    assert!(Slot::new(STAY_SLOT.name()).check().is_err());
    Ok(())
}

#[cfg(all(feature = "dev", panic = "unwind"))]
#[test]
fn a_failed_frame_cannot_spend_or_replace_successful_requests() -> Result {
    #[derive(Scene, Default)]
    struct Lobby;

    let ask = |saves: Saves<'_>, mut outbox: Outbox<'_>, pause: Pause<'_>, mut audio: Audio<'_>| {
        audio.layer("room", SoundAsset::new("sounds/kept"));
        saves.save::<Score>(Slot::new("other"));
        assert_eq!(outbox.send(Mark), Delivery::Queued);
        pause.off();
    };

    let fail = |saves: Saves<'_>,
                mut request: Request<'_>,
                mut outbox: Outbox<'_>,
                pause: Pause<'_>,
                mut audio: Audio<'_>| {
        saves.save::<Score>(Slot::AUTO);
        request.scene(Lobby).restoring::<Score>(Slot::new("late"));
        assert_eq!(outbox.send(Mark), Delivery::Queued);
        pause.on();
        audio.layer("room", SoundAsset::new("sounds/refused"));
        let _ = audio
            .play_any(&[
                SoundAsset::new("sounds/gone"),
                SoundAsset::new("sounds/refused"),
            ])
            .pitch_between(0.9, 1.1);
        assert!(std::hint::black_box(false), "discard only this handler");
    };

    for continued in [true, false] {
        let mut game = Game::new("Guard")
            .save(|| Score(9))
            .scene(move |scene: &mut Scene<Lobby>| {
                scene.accepts::<Lobby>();
                scene.rules(|mut commands: Commands<'_, Mark>| {
                    let _ = commands.read().count();
                });
                scene.each_frame((ask, fail));
            })
            .test_setup()
            .with_save(Slot::AUTO, Score(2))
            .start()?;
        game.screens.active_mut().primary_mut().left_out = continued.then(Vec::new);
        let frame = game.draw_sample(0.01, Some(1.0), None);
        assert_eq!(frame.is_ok(), continued, "{frame:?}");
        assert_eq!(game.slot::<Score>(Slot::AUTO), Loaded::Ready(Score(2)));
        if continued {
            assert_eq!(game.screen().sounds().len(), 0);
            let room = game.screen().sound_layer("room", 0);
            assert_eq!(room.len(), 1);
            assert_eq!(room[0].sound, SoundAsset::new("sounds/kept"));
            assert_eq!(
                game.slot::<Score>(Slot::new("other")),
                Loaded::Ready(Score(9))
            );
        } else {
            assert_eq!(
                game.screens
                    .active_mut()
                    .primary_mut()
                    .submission
                    .save_requests
                    .get_mut()
                    .len(),
                1
            );
            assert_eq!(
                game.screens
                    .active()
                    .primary()
                    .submission
                    .requested_pause
                    .get(),
                Some(false)
            );
        }
        let screen = game.screens.active_mut().primary_mut();
        assert_eq!(screen.submission.outbox.get_mut().len(), 1);
        assert!(screen.submission.requested_scene.get_mut().is_none());
    }
    Ok(())
}

#[test]
fn the_next_occupant_does_not_inherit_the_previous_screen_request() -> Result {
    #[derive(Scene, Default)]
    struct Porch;
    #[derive(Scene)]
    struct Beyond;
    let mut game = Game::new("Porch")
        .scene(|scene: &mut Scene<Porch>| {
            scene.accepts::<Beyond>();
            scene.each_frame(|mut request: Request<'_>| {
                let _ = request.scene(Beyond);
            });
        })
        .scene(|_: &mut Scene<Beyond>| {})
        .test()?;
    let old = game.join()?;
    game.step()?;
    game.screen().__view_as(old);
    game.draw_sample(0.01, Some(1.0), None)?;
    game.leave(old);
    let next = game.join()?;
    assert_ne!(old, next);
    game.screen().__view_as(next);
    game.step()?;
    assert!(
        game.scene::<Porch>().is_ok(),
        "stale scene request crossed a seat change"
    );
    game.draw_sample(0.01, Some(1.0), None)?;
    game.step()?;
    assert!(game.scene::<Beyond>().is_ok());
    Ok(())
}

#[test]
fn a_rejected_image_cannot_lend_its_tick_or_entities_to_fallback() -> Result {
    fn room() -> Game {
        Game::new("One").scene(|scene: &mut Scene| {
            scene.on_enter(|mut entities: Entities<'_>| {
                entities.spawn((Transform2d::ORIGIN,));
            });
        })
    }
    let fresh = room().test()?;
    let mut previous = room().test()?;
    previous.step_ticks(5)?;
    // The column directory is intact. Only the SDK allocator's counter is inconsistent.
    previous.session.world_mut().corrupt_identity_counter();
    let transfer = previous.__take_reload_handoff()?;
    let (fallback, kept, reason, _, _) = room().__start_for_reload(&transfer)?;
    assert!(!kept);
    assert!(reason.is_some_and(|why| why.contains("identity counter")));
    assert_eq!(fallback.committed_tick(), 0);
    assert_eq!(fallback.session.world().runtime().len(), 1);
    assert_eq!(fallback.digest(), fresh.digest());
    Ok(())
}

#[test]
fn the_schedule_names_the_same_slot_and_permissions_as_the_tick_witness() -> Result {
    let mut game = arena().test()?;
    let schedule = game.definition.program().rule_schedule();
    let rows = schedule.as_array().expect("schedule");
    let scoring = rows
        .iter()
        .find(|row| {
            row["name"]
                .as_str()
                .is_some_and(|name| name.ends_with("::score"))
        })
        .expect("score callback");
    assert_eq!(scoring["stage"], "rule");
    for (field, kind, name) in [
        ("reads", "command/", "Mark"),
        ("writes", "resource/", "Score"),
    ] {
        assert!(
            scoring[field]
                .as_array()
                .expect("permissions")
                .iter()
                .any(|entry| entry
                    .as_str()
                    .is_some_and(|path| path.starts_with(kind) && path.ends_with(name))),
            "{schedule}"
        );
    }
    assert!(
        rows.windows(2)
            .all(|pair| pair[0]["slot"].as_u64() < pair[1]["slot"].as_u64())
    );
    game.start_recording()?;
    game.step()?;
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    {
        let run = game.finish_recording().expect("recorded");
        let text = arena().trace_input(run, 1, None, [128, 128])?;
        let marked: serde_json::Value = serde_json::from_str(&text).expect("witness");
        let rule = marked["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .find(|row| row["slot"] == scoring["slot"])
            .expect("marked the compiled slot");
        assert_eq!(rule["rule"], scoring["name"]);
        assert_eq!(rule["ran"], true);
        assert!(
            rule["changes"]
                .as_array()
                .expect("writes")
                .iter()
                .any(|change| change["path"]
                    .as_str()
                    .is_some_and(|path| path.ends_with("Score"))),
            "{marked}"
        );
    }
    Ok(())
}

#[test]
fn a_direct_world_edit_keeps_history_in_step_without_a_host_callback() -> Result {
    use crate::{
        execution::RuleFunction,
        run::input::AdmittedInput,
        runtime::{CommitPolicy, Operation, TripOutputs},
    };

    let mut game = Game::new("Edit baseline")
        .max_entities(1)
        .resource(Score(0))
        .scene(|scene: &mut Scene| {
            scene.rules(|mut score: ResMut<'_, Score>| score.0 += 1);
        })
        .test()?;
    let item = game.spawn((Transform2d::at(1, 2),))?;
    game.step()?;
    let input = game.session.controls().inputs.clone();
    let world = game.session.world_mut();
    let slot = world.read().handle(item.stable()).unwrap().slot;
    let timeline = world.runtime().timeline();
    let edit = || Operation::Manual((|mut score: ResMut<'_, Score>| score.0 = 41).compile());
    assert!(world.apply_edit(edit(), &input)?);
    assert_eq!(world.runtime().timeline(), timeline + 1);
    assert!(!world.apply_edit(edit(), &input)?);
    assert_eq!(world.runtime().timeline(), timeline + 1);
    assert!(world.publish_current());
    let page = world.runtime().latest().unwrap();
    assert_eq!(page.timeline(), timeline + 1);
    assert!(page.previous_id().is_none());
    assert!(!page.pair_valid(slot));
    drop(page);

    let mut out = TripOutputs::default();
    let endpoint = world.advance(
        AdmittedInput::check(&input)?,
        true,
        CommitPolicy {
            checkpoints: false,
            digest: true,
        },
        &mut out,
    )?;
    assert_eq!(world.state().resources.get::<Score>().unwrap().0, 42);
    let fail = Operation::Manual(
        (|mut score: ResMut<'_, Score>, mut entities: Entities<'_>| {
            score.0 = 99;
            entities.spawn(());
        })
        .compile(),
    );
    assert!(world.apply_edit(fail, &input).is_err());
    assert_eq!(world.runtime().endpoint(), endpoint);
    assert_eq!(world.state().resources.get::<Score>().unwrap().0, 42);
    assert_eq!(out.pending(), 1);
    let committed = out.take();
    assert_eq!(committed.endpoint, endpoint);
    let digest = committed.digest;
    out.recycle(committed);

    world.rewind(1)?;
    assert_eq!(world.state().resources.get::<Score>().unwrap().0, 41);
    assert!(world.rewind(1).is_err());
    assert!(world.replay_next(
        CommitPolicy {
            checkpoints: false,
            digest: false
        },
        &mut out
    )?);
    assert_eq!(world.state().resources.get::<Score>().unwrap().0, 42);
    assert_eq!(
        Some(
            world
                .runtime()
                .world_digest(world.state(), |_, _| {})
                .unwrap()
        ),
        digest
    );
    Ok(())
}
