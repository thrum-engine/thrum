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
