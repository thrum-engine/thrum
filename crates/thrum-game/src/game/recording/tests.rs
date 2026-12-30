mod action_identity {
    use crate::{Recording, RulesModule, prelude::*};

    mod former {
        use crate::prelude::*;
        #[derive(Actions)]
        pub(super) struct Steer {
            #[bind(Key::Space)]
            pub(super) jump: Button,
            #[bind(Key::R)]
            pub(super) roll: Button,
        }
    }

    #[derive(Actions)]
    struct Steer {
        #[bind(Key::Space)]
        jump: Button,
        #[bind(Key::T)]
        talk: Button,
    }

    mod rules {
        use crate::prelude::*;
        #[expect(
            clippy::needless_pass_by_value,
            reason = "rule inputs are passed by value"
        )]
        pub(super) fn sample<A: Actions>(input: Inputs<'_, A>) {
            let _ = input.of(Player::FIRST);
        }
    }

    fn game<A: Actions>() -> Game {
        Game::new("Steering")
            .add(RulesModule::declared(
                module_path!(),
                "crate::game::recording::tests::action_identity::rules",
                Some("sample"),
                None,
                (None, None, "thrum-game", None),
            ))
            .scene(|scene: &mut Scene| scene.rules(rules::sample::<A>))
    }

    /// The two layouts use identical bits. The second button used to be Roll.
    fn recorded(roll: bool) -> Result<Recording> {
        let mut live = game::<Steer>().test()?;
        live.start_recording()?;
        live.press(if roll { Steer::TALK } else { Steer::JUMP });
        live.step()?;
        let mut run = live.finish_recording().expect("recorded");
        run.0.actions = game::<former::Steer>()
            .test()?
            .definition
            .program()
            .input
            .frame_layout();
        Ok(run)
    }

    fn lost_button() -> Result<String> {
        game::<Steer>().play_run(recorded(false)?)?;
        let Err(refusal) = game::<Steer>().play_run(recorded(true)?) else {
            panic!("Roll replayed as Talk");
        };
        let message = refusal.to_string();
        assert!(message.contains("Steer.roll at tick 1"), "{message}");
        Ok(message)
    }

    #[test]
    fn replay_refuses_an_action_that_has_vanished() -> Result {
        lost_button().map(drop)
    }

    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    #[test]
    fn trace_and_replay_agree_when_an_action_vanishes() -> Result {
        let message = lost_button()?;
        game::<Steer>().trace_input(recorded(false)?, 1, None, [640, 360])?;
        let trace = game::<Steer>()
            .trace_input(recorded(true)?, 1, None, [640, 360])
            .expect_err("trace read Roll as Talk");
        assert_eq!(trace.to_string(), message);
        Ok(())
    }
}

/// A game that counts its ticks. Only the Mac's shell writes a recording to a file as it plays.
#[cfg(all(thrum_play, target_os = "macos"))]
mod laps {
    use crate::{RulesModule, prelude::*};

    #[derive(Resource, Default)]
    pub(super) struct Laps(pub(super) u32);

    mod rules {
        use super::Laps;
        use crate::prelude::*;

        pub(super) fn lap(mut laps: ResMut<'_, Laps>) {
            laps.0 += 1;
        }
    }

    pub(super) fn game() -> Game {
        Game::new("Laps")
            .add(RulesModule::declared(
                module_path!(),
                "crate::game::recording::tests::laps::rules",
                Some("laps"),
                None,
                (None, None, "thrum-game", None),
            ))
            .resource(Laps::default())
            .scene(|scene: &mut Scene| scene.rules(rules::lap))
    }
}

#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
#[test]
fn refusal_before_or_after_a_commit_cannot_turn_a_replay_into_live_input() -> crate::Result {
    for mismatch_after in [true, false] {
        let mut original = laps::game().test()?;
        original.start_recording()?;
        original.step_ticks(2)?;
        let mut recorded = original.finish_recording().unwrap();
        if mismatch_after {
            recorded.0.ticks[0].digest ^= 1;
        } else {
            recorded.0.ticks[0].tick += 1;
        }
        let mut replay = laps::game().open_recording(recorded)?;
        let error = replay.replay_commit().unwrap_err().to_string();
        let tick = u64::from(mismatch_after);
        assert_eq!(replay.committed_tick(), tick);
        assert!(
            replay.replay_commit().is_err(),
            "clock lost replay refusal after {error}"
        );
        assert!(
            replay.dev_step(1).is_err(),
            "tool took live input after {error}"
        );
        assert_eq!(replay.committed_tick(), tick);
        assert!(!replay.session.replay_finished());
    }
    Ok(())
}

#[cfg(all(thrum_play, target_os = "macos"))]
#[test]
fn a_recording_cut_off_in_its_last_outcome_replays_the_input_once() {
    use super::Recording;
    use laps::{Laps, game};
    use thrum_test_support::Scratch;

    let folder = Scratch::new("cut-recording");
    let file = folder.join("laps.run");
    let mut played = game().test().unwrap();
    played.record_to_file(&file).unwrap();
    played.step_ticks(5).unwrap();
    drop(played);
    let whole = std::fs::read(&file).unwrap();
    let last = whole[..whole.len() - 1]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .unwrap()
        + 1;
    let zeroed: Vec<u8> = whole[..last].iter().copied().chain([0; 40]).collect();
    for (cut, ticks, short) in [
        (&whole[..], 5, false),
        (&whole[..whole.len() - 1], 5, false),
        (&whole[..whole.len() - 2], 4, true),
        (&whole[..last + 3], 4, true),
        (&whole[..last], 4, true),
        (&zeroed[..], 4, true),
    ] {
        std::fs::write(&file, cut).unwrap();
        let run = Recording::read(&file).unwrap();
        assert_eq!(run.digests().last().unwrap().0, ticks);
        assert_eq!(run.cut_off(), short);
        #[cfg(all(feature = "dev", thrum_ui))]
        if short {
            let trace = game()
                .trace_input(Recording::read(&file).unwrap(), 5, None, [640, 360])
                .expect_err("a final input without an outcome was traced as a commit");
            assert!(trace.to_string().contains("T0901"), "{trace}");
        }
        let mut replayed = game().play_run(run).unwrap();
        replayed.screen().picture(true).unwrap();
        let notices = replayed.screen().diagnostics().join("\n");
        assert_eq!(
            notices.matches("T0904").count(),
            usize::from(short),
            "{notices}"
        );
        assert_eq!(
            u64::from(replayed.resource::<Laps>().unwrap().0),
            5,
            "{} of {} bytes",
            cut.len(),
            whole.len()
        );
    }
    // A bad line with whole ones after it was not cut off, and a file cut in its header holds no run.
    let mut damaged = whole.clone();
    damaged[last - 3] = b'?';
    for bad in [&damaged[..], &whole[..30]] {
        std::fs::write(&file, bad).unwrap();
        assert!(Recording::read(&file).is_err());
    }
}

#[cfg(all(thrum_play, target_os = "macos"))]
#[test]
fn a_recording_that_cannot_be_written_ends_and_play_goes_on() {
    use super::Recording;
    use laps::game;
    use thrum_test_support::Scratch;

    let folder = Scratch::new("full-recording");
    let file = folder.join("laps.run");
    let mut played = game().test().unwrap();
    played.record_to_file(&file).unwrap();
    played.step_ticks(2).unwrap();
    // A handle that takes no writes stands in for a disk with no room.
    played
        .session
        .record_mut()
        .recorded_file
        .as_mut()
        .unwrap()
        .file = std::fs::File::open(&file).unwrap();
    played.step_ticks(3).unwrap();
    assert_eq!(played.committed_tick(), 5);
    let said = played.screen().diagnostics().join("\n");
    assert_eq!(said.matches("T0905").count(), 1, "{said}");
    assert_eq!(
        Recording::read(&file).unwrap().digests().last().unwrap().0,
        2
    );
}

#[cfg(all(thrum_play, target_os = "macos"))]
#[test]
fn the_input_is_on_disk_before_its_first_rule_and_a_hang_can_be_replayed() -> crate::Result {
    use crate::{RulesModule, prelude::*};
    static PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    fn observe(_: Tick) {
        let path = PATH.get().unwrap();
        std::fs::copy(path, path.with_extension("seen")).unwrap();
    }
    let temp = thrum_test_support::Scratch::new("admitted");
    let file = temp.join("admitted.run");
    PATH.set(file.clone()).unwrap();
    let make = || {
        Game::new("Before")
            .add(RulesModule::declared(
                module_path!(),
                "crate::game::recording::tests",
                Some("before"),
                None,
                (None, None, "thrum-game", None),
            ))
            .scene(move |scene: &mut Scene| {
                scene.rules(observe);
            })
    };
    let mut game = make().test()?;
    game.record_to_file(&file)?;
    game.step()?;
    drop(game);
    let at_step = std::fs::read(file.with_extension("seen")).unwrap();
    assert_eq!(std::str::from_utf8(&at_step).unwrap().lines().count(), 3);
    assert!(at_step.starts_with(b"THRUM RUN 2\n"));
    std::fs::write(&file, at_step).unwrap();
    let interrupted = super::Recording::read(&file)?;
    assert!(interrupted.cut_off());
    assert_eq!(interrupted.digests().count(), 1);
    let resumed = make().play_run(interrupted)?;
    assert_eq!(resumed.committed_tick(), 1);
    Ok(())
}

#[cfg(all(thrum_play, target_os = "macos"))]
#[test]
fn cancel_retry_and_legacy_streams_keep_the_same_verified_digest() -> crate::Result {
    use super::Recording;
    let temp = thrum_test_support::Scratch::new("record-retry");
    let file = temp.join("retry.run");
    let mut game = laps::game().test()?;
    game.record_to_file(&file)?;
    game.step()?;
    let digest = game.digest();
    drop(game);
    let bytes = std::fs::read_to_string(file).unwrap();
    let parts: Vec<_> = bytes.lines().collect();
    let [tag, header, input, committed] = parts[..] else {
        panic!("expected exactly one pair")
    };
    let refused = r#"{"refused":{"tick":1}}"#;
    let read = |tail: &str| Recording::from_bytes(format!("{tag}\n{header}\n{tail}\n").as_bytes());
    assert!(read(committed).is_err());
    assert!(read(refused).is_err());
    assert!(read(&format!("{input}\n{committed}\n{input}")).is_err());
    assert!(read(&format!("{input}\n{{")).is_err());
    let cancelled = read(&format!("{input}\n{refused}"))?;
    assert!(!cancelled.cut_off());
    assert_eq!(laps::game().play_run(cancelled)?.committed_tick(), 0);
    let mut first: serde_json::Value = serde_json::from_str(input).unwrap();
    first["admitted"]["input"]["cancel_restore"] = serde_json::Value::Bool(true);
    let tried = read(&format!(
        "{input}\n{refused}\n{first}\n{input}\n{committed}"
    ))?;
    assert_eq!(tried.digests().last(), Some((1, digest)));
    assert!(!tried.0.ticks[0].input.cancel_restore);
    let whole = serde_json::to_string(&tried.0.ticks[0]).unwrap();
    assert_eq!(laps::game().play_run(tried)?.digest(), digest);
    let old = Recording::from_bytes(format!("THRUM RUN 1\n{header}\n{whole}\n").as_bytes())?;
    assert!(!old.cut_off());
    assert_eq!(laps::game().play_run(old)?.digest(), digest);
    Ok(())
}

#[test]
fn a_recorded_scene_is_found_by_the_name_the_game_writes() -> crate::Result {
    use crate::{Game, Scene};
    #[derive(crate::Scene, Default)]
    struct Opening;

    let game = Game::new("Recorded label")
        .scene(|_: &mut Scene<Opening>| {})
        .test()?;
    let input = super::Portable::new(&Opening)?;
    assert!(input.name.starts_with("thrum::"), "{}", input.name);
    let restored = game
        .definition
        .program()
        .read_scene(&input.name, &input.bytes)?;
    assert_eq!(restored.id(), std::any::TypeId::of::<Opening>());
    Ok(())
}

mod command_identity {
    use crate::{RulesModule, prelude::*};

    #[derive(Resource, Default)]
    struct Count(u32);

    fn counter() -> crate::NewGame {
        Game::new("Receipts")
            .add(RulesModule::declared(
                module_path!(),
                "crate::game::recording::tests::command_identity",
                Some("receipts"),
                None,
                (None, None, "thrum", None),
            ))
            .resource(Count::default())
    }

    #[derive(Command)]
    struct Registered;

    #[derive(Command)]
    struct Unread;

    fn earn(mut commands: Commands<'_, Registered>, mut count: ResMut<'_, Count>) {
        if commands.read().next().is_some() {
            count.0 += 1;
        }
    }

    #[cfg(feature = "dev")]
    #[test]
    fn retrying_a_refused_turn_does_not_repeat_the_recorded_command() -> Result {
        fn pair(mut commands: Commands<'_, Registered>, mut count: ResMut<'_, Count>) -> Result {
            let n = commands.read().count();
            if n != 2 {
                return Err(Error::invalid("pair", format!("marks received = {n}")));
            }
            count.0 += 2;
            Ok(())
        }

        let mut original = counter()
            .scene(|scene: &mut Scene| scene.rules(earn))
            .test()?;
        original.start_recording()?;
        assert_eq!(original.send(Registered), Delivery::Queued);
        original.step()?;
        let recording = original.finish_recording().expect("a single mark");

        let mut target = counter()
            .scene(|scene: &mut Scene| scene.rules(pair))
            .carry(recording)?;
        let before = target.digest();
        for attempt in 1..=2 {
            let error = target
                .dev_step(1)
                .expect_err("a lone mark cannot make a pair");
            assert!(
                error.to_string().contains("marks received = 1"),
                "attempt {attempt}: {error}"
            );
            assert_eq!(target.committed_tick(), 0);
            assert_eq!(target.digest(), before);
        }
        // A new command with the same value is a second intent and must count.
        assert_eq!(target.send(Registered), Delivery::Queued);
        target.dev_step(1)?;
        assert_eq!(target.committed_tick(), 1);
        assert_eq!(target.resource::<Count>()?.0, 2);
        Ok(())
    }

    #[cfg(feature = "dev")]
    #[test]
    fn a_full_recorded_turn_can_retry_after_the_combined_pause_limit() -> Result {
        use crate::run::input::TickInputs;
        let build = || counter().scene(|scene: &mut Scene| scene.rules(earn));
        for recording in [false, true] {
            for full in [false, true] {
                let mut original = build().test()?;
                original.start_recording()?;
                let count = TickInputs::MAX_PAUSES / 2 - usize::from(!full);
                for _ in 0..count {
                    original.pause();
                    original.unpause();
                }
                original.step()?;
                let mut target =
                    build().carry(original.finish_recording().expect("a full turn"))?;
                if recording {
                    target.start_recording()?;
                }
                assert_eq!(target.send(Registered), Delivery::Queued);
                target.pause();
                target.unpause();
                if full {
                    let before = target.digest();
                    let error = target
                        .step()
                        .expect_err("the combined pause list is over capacity");
                    assert!(error.to_string().contains("pause"), "{error}");
                    assert_eq!(target.committed_tick(), 0);
                    assert_eq!(target.digest(), before);
                }
                // Refuse the overfull local pause list once. Preserve the recorded turn
                // and the independent command. At capacity there is no refusal.
                target
                    .step()
                    .unwrap_or_else(|e| panic!("recording={recording}, full={full}: {e}"));
                assert_eq!(target.committed_tick(), 1);
                assert_eq!(target.resource::<Count>()?.0, 1);
                if recording {
                    let run = target.finish_recording().expect("a committed turn");
                    assert_eq!(run.0.ticks.len(), 1);
                    assert_eq!(run.0.ticks[0].input.pauses.len(), TickInputs::MAX_PAUSES);
                }
            }
        }
        Ok(())
    }

    #[cfg(feature = "dev")]
    #[test]
    fn retrying_a_turn_keeps_each_recorded_request_once() -> Result {
        fn open(mut offers: Offers<'_, u32>) {
            offers.open(Offer::to(Player::FIRST).choices([11, 12]));
        }
        fn accept(mut offers: Offers<'_, u32>) {
            let _ = offers.accept().count();
        }
        let build = || {
            counter().scene(|scene: &mut Scene| {
                scene.on_enter(open);
                scene.rules((earn, accept));
            })
        };
        let mut original = build().test()?;
        original.start_recording()?;
        original.pause();
        original.unpause();
        let other = original.join()?;
        let hand = original.offer::<u32>(Player::FIRST).expect("a hand");
        original.screen().reply(hand.offer, 12_u32);
        assert_eq!(original.send(Registered), Delivery::Queued);
        original.step()?;
        let mut target = build().carry(original.finish_recording().expect("a single turn"))?;
        target.pause();
        target.unpause();
        assert_eq!(target.send(Registered), Delivery::Queued);
        for attempt in 1..=2 {
            let admission = target.admit_tick()?;
            let inputs = &target.session.controls().inputs;
            assert_eq!(
                (
                    inputs.pause.len(),
                    inputs.roster.len(),
                    inputs.replies.len(),
                    inputs.commands.len()
                ),
                (4, 1, 1, 2),
                "attempt {attempt}"
            );
            let refusal = Err(Error::invalid("rule", "refused before commit"));
            let error = target.settle_tick(admission, refusal).expect_err("refused");
            assert!(error.to_string().contains("refused before commit"));
            assert_eq!(target.committed_tick(), 0);
        }
        target.dev_step(1)?;
        assert_eq!(target.committed_tick(), 1);
        assert_eq!(target.players().status(other), PlayerStatus::Here);
        assert!(target.offer::<u32>(Player::FIRST).is_none());
        Ok(())
    }

    #[cfg(feature = "dev")]
    #[test]
    fn a_full_recorded_turn_leaves_the_screen_command_for_the_next_tick() -> Result {
        use crate::run::input::TickInputs;
        fn count(mut commands: Commands<'_, Registered>, mut count: ResMut<'_, Count>) {
            for _ in commands.read() {
                count.0 += 1;
            }
        }
        let build = || {
            counter().scene(|scene: &mut Scene| {
                scene.rules(count);
                scene.each_frame(|mut outbox: Outbox<'_>| {
                    assert_eq!(outbox.send(Registered), Delivery::Queued);
                });
            })
        };
        let limit = TickInputs::MAX_COMMANDS;
        for reserved in [limit - 1, limit] {
            // Build a real turn one accepted batch at a time.
            let mut original = build().test()?;
            let mut written = 0;
            let turn = loop {
                original.start_recording()?;
                for _ in 0..8.min(reserved - written) {
                    assert_eq!(original.send(Registered), Delivery::Queued);
                    written += 1;
                }
                original.step()?;
                let run = original.finish_recording().expect("a committed turn");
                assert_eq!(run.0.ticks[0].input.commands.len(), written);
                if written == reserved {
                    break run;
                }
                original = build().carry(run)?;
            };
            for recording in [false, true] {
                let mut target =
                    build().carry(crate::game::recording::Recording(turn.0.clone()))?;
                if recording {
                    target.start_recording()?;
                }
                target.screen().advance(seconds(0.016))?;
                if reserved < limit {
                    assert_eq!(target.send(Registered), Delivery::Queued);
                }
                assert_eq!(target.send(Registered), Delivery::Closed);
                target.step()?;
                assert_eq!(target.resource::<Count>()?.0 as usize, limit);
                target.step()?;
                assert_eq!(target.resource::<Count>()?.0 as usize, limit + 1);
                if recording {
                    let final_run = target.finish_recording().expect("two committed turns");
                    assert_eq!(final_run.0.ticks[0].input.commands.len(), limit);
                    assert_eq!(final_run.0.ticks[1].input.commands.len(), 1);
                    assert_eq!(build().play_run(final_run)?.digest(), target.digest());
                }
            }
        }
        Ok(())
    }

    #[test]
    fn both_local_senders_require_the_receiving_type() -> Result {
        let game = || {
            counter().scene(|scene: &mut Scene| {
                scene.rules(earn);
                scene.each_frame(|mut outbox: Outbox<'_>| {
                    assert_eq!(outbox.send(Unread), Delivery::Closed);
                    assert_eq!(outbox.send(Registered), Delivery::Queued);
                });
            })
        };
        let mut live = game().test()?;
        live.start_recording()?;
        assert_eq!(live.send(Unread), Delivery::Closed);
        live.screen().advance(seconds(0.016))?;
        live.step()?;
        assert_eq!(live.resource::<Count>()?.0, 1);
        let tape = live.finish_recording().unwrap();
        let replay = game().play_run(tape)?;
        assert_eq!(live.digest(), replay.digest());
        Ok(())
    }

    #[test]
    fn one_recording_label_cannot_name_two_command_types() {
        let first = {
            #[derive(Command)]
            struct Claim;
            fn earn(mut commands: Commands<'_, Claim>, mut count: ResMut<'_, Count>) {
                if commands.read().next().is_some() {
                    count.0 += 1;
                }
            }
            earn
        };
        let second = {
            #[derive(Command)]
            struct Claim;
            fn spend(mut commands: Commands<'_, Claim>, mut count: ResMut<'_, Count>) {
                if commands.read().next().is_some() {
                    count.0 += 2;
                }
            }
            spend
        };
        let game = counter().scene(move |scene: &mut Scene| scene.rules((first, second)));
        let Err(error) = game.test() else {
            panic!("both readers shared the same recording label");
        };
        assert!(error.to_string().contains("Claim"), "{error}");
    }

    #[test]
    fn replay_cannot_turn_an_unrelated_command_into_a_claim() -> Result {
        let (rule, label) = {
            #[derive(Command)]
            struct Claim;
            fn earn(mut commands: Commands<'_, Claim>, mut count: ResMut<'_, Count>) {
                if commands.read().next().is_some() {
                    count.0 += 1;
                }
            }
            (earn, crate::names::type_name::<Claim>())
        };
        let game = || counter().scene(move |scene: &mut Scene| scene.rules(rule));
        let mut live = game().test()?;
        live.start_recording()?;
        let delivery = {
            #[derive(Command)]
            struct Claim;
            assert_eq!(crate::names::type_name::<Claim>(), label);
            live.send(Claim)
        };
        live.step()?;
        let run = live.finish_recording().unwrap();
        let replay = game().play_run(run)?;
        assert_eq!(live.resource::<Count>()?.0, 0);
        assert_eq!(replay.resource::<Count>()?.0, 0);
        assert_eq!(live.digest(), replay.digest());
        assert_eq!(delivery, Delivery::Closed);
        Ok(())
    }
}

mod model_command {
    use crate::{RulesModule, prelude::*};

    #[derive(Command)]
    struct Pick<T: Data>(T);

    fn choose(mut commands: Commands<'_, Pick<ModelAsset>>) {
        let _ = commands.read().count();
    }

    fn museum() -> Game {
        Game::new("Museum")
            .add(RulesModule::declared(
                module_path!(),
                "crate::game::recording::tests::model_command",
                Some("museum"),
                None,
                (None, None, "thrum", None),
            ))
            .scene(|scene: &mut Scene| scene.rules(choose))
    }

    #[test]
    fn a_model_inside_a_command_keeps_its_original_recording_name() -> Result {
        const OLD: &str = "thrum::frame::model::asset::ModelAsset";
        const MOVED: &str = "thrum::frame::model::asset::geometry::ModelAsset";
        const CRATE: ModelAsset = ModelAsset::new("props/crate", [-0.5; 3], [0.5; 3]);
        let mut game = museum().test()?;
        game.start_recording()?;
        assert_eq!(game.send(Pick(CRATE)), Delivery::Queued);
        game.step()?;
        let run = game.finish_recording().unwrap();
        let text = serde_json::to_string(&run.0).unwrap();
        let old = text.replace(MOVED, OLD);
        assert_eq!(old.matches(OLD).count(), 1);
        for spelling in [OLD, MOVED] {
            let bytes = old.replace(OLD, spelling);
            let replay = museum().play_run(crate::Recording::from_bytes(bytes.as_bytes())?)?;
            assert_eq!(replay.committed_tick(), 1);
            assert_eq!(replay.digest(), game.digest());
        }
        assert_eq!(text, old);
        Ok(())
    }
}

#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
#[test]
fn the_recovery_file_belongs_to_the_admitted_session() -> crate::Result {
    let a = thrum_test_support::Scratch::new("recover-a");
    let b = thrum_test_support::Scratch::new("recover-b");
    let file = a.join("run.thrum-rec");
    let mut one = laps::game().test()?;
    one.session.record_mut().keep_in(Some(a.path().to_owned()));
    one.retain_inputs()?;
    one.step_ticks(2)?;
    let admitted = std::fs::read(&file).expect("a committed prefix");

    // A replacement may prepare its own history and then fail to install.
    let mut candidate = laps::game().test()?;
    candidate.retain_inputs()?;
    assert_eq!(
        std::fs::read(&file).expect("same run").len(),
        admitted.len()
    );
    assert_eq!(std::fs::read(&file).expect("same run"), admitted);
    let mut two = laps::game().test()?;
    two.session.record_mut().keep_in(Some(b.path().to_owned()));
    two.retain_inputs()?;
    two.step()?;
    one.step()?;
    assert_eq!(
        crate::Recording::read(b.join("run.thrum-rec"))?
            .0
            .ticks
            .len(),
        1
    );
    assert_eq!(crate::Recording::read(&file)?.0.ticks.len(), 3);
    let _ended = one.finish_recording_at_reload();
    candidate
        .session
        .record_mut()
        .take_recovery(one.session.record_mut());
    candidate.step_ticks(2)?;
    assert_eq!(crate::Recording::read(file)?.0.ticks.len(), 2);
    Ok(())
}
