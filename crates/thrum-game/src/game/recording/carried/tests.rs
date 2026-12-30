use std::cell::Cell;

use serde_json::json;

use crate::{Recording, RulesModule, TestGame, prelude::*};

/// What both editions of the rules write, so that one's world fits the other.
#[derive(Resource, Default)]
struct Climb {
    height: i32,
    jumps: i32,
    held: i32,
    turned: Num,
}

thread_local! {
    /// Where the rules start both settings, which an edit changes.
    static START: Cell<f32> = const { Cell::new(3.0) };
}

#[derive(Settings)]
struct Feel {
    #[slider(1.0..=9.0, default = START.get())]
    lift: Num,
    #[slider(1.0..=9.0, default = START.get())]
    drift: Num,
}

/// The rules a turn was recorded under.
mod first {
    use super::{Climb, Post};
    use crate::prelude::*;

    #[derive(Actions)]
    pub(super) struct Steer {
        #[bind(Key::S)]
        pub(super) brake: Button,
        #[bind(Key::Space)]
        pub(super) jump: Button,
        #[bind(Keys::A_D)]
        pub(super) turn: Axis,
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "SDK rule parameters are passed by value"
    )]
    pub(super) fn climb(steer: Inputs<'_, Steer>, mut climb: ResMut<'_, Climb>) {
        let steer = steer.of(Player::FIRST);
        climb.height += 2 * i32::from(steer.jump.pressed);
        climb.jumps += i32::from(steer.jump.pressed);
        climb.held += i32::from(steer.jump.held);
        climb.turned += *steer.turn;
    }

    pub(super) fn fence(mut entities: Entities<'_>) {
        for height in 0..3 {
            entities.spawn((Post(height),));
        }
    }
}

/// The same rules after an edit: a jump goes higher, one action went and another came.
mod edited {
    use super::Climb;
    use crate::prelude::*;

    #[derive(Actions)]
    pub(super) struct Steer {
        #[bind(Keys::A_D)]
        pub(super) turn: Axis,
        #[bind(Key::F)]
        pub(super) dash: Button,
        #[bind(Key::Space)]
        pub(super) jump: Button,
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "SDK rule parameters are passed by value"
    )]
    pub(super) fn climb(steer: Inputs<'_, Steer>, mut climb: ResMut<'_, Climb>) {
        let steer = steer.of(Player::FIRST);
        climb.height += 3 * i32::from(steer.jump.pressed) + 100 * i32::from(steer.dash.pressed);
        climb.jumps += i32::from(steer.jump.pressed);
        climb.held += i32::from(steer.jump.held);
        climb.turned += *steer.turn;
    }
}

const fn declared(path: &'static str, digest: &'static str) -> RulesModule {
    RulesModule::declared(
        module_path!(),
        path,
        Some(digest),
        None,
        (None, None, "thrum-game", None),
    )
}

fn game() -> Game {
    let module = "crate::game::recording::carried::tests::first";
    Game::new("Climb")
        .add(declared(module, "first"))
        .resource(Climb::default())
        .settings::<Feel>()
        .scene(|scene: &mut Scene| scene.rules(first::climb))
}

fn edited() -> Game {
    let module = "crate::game::recording::carried::tests::edited";
    Game::new("Climb")
        .add(declared(module, "edited"))
        .resource(Climb::default())
        .settings::<Feel>()
        .scene(|scene: &mut Scene| scene.rules(edited::climb))
}

/// Ten ticks from the middle of a play: a jump at once, one more, a turn and, at last, the brake.
fn turn() -> Recording {
    use first::Steer;
    let mut game = game().test().expect("a game");
    for _ in 0..3 {
        game.press(Steer::JUMP);
        game.step().expect("a tick");
    }
    game.start_recording().expect("a recording");
    for tick in 0..10 {
        if [0, 4].contains(&tick) {
            game.press(Steer::JUMP);
        }
        if tick == 5 {
            game.hold(Steer::JUMP);
        }
        game.steer(Steer::TURN, i32::from(tick > 6));
        if tick == 9 {
            game.press(Steer::BRAKE);
        }
        game.step().expect("a tick");
    }
    let climb = game.resource::<Climb>().expect("a climb");
    assert_eq!((climb.height, climb.jumps, climb.held), (12, 6, 10));
    game.finish_recording().expect("a recorded turn")
}

fn climbed(game: &TestGame) -> (u64, i32, i32, i32, Num) {
    let climb = game.resource::<Climb>().expect("a climb");
    (
        game.committed_tick(),
        climb.height,
        climb.jumps,
        climb.held,
        climb.turned,
    )
}

#[test]
fn a_turn_goes_on_under_rules_that_were_edited_since() -> Result {
    let mut game = edited().carry(turn())?;
    // The world of the old rules, though the actions in it are not the ones these rules declare.
    assert_eq!(climbed(&game), (3, 6, 3, 3, num(0.0)));
    let status = game.carried_status().expect("a turn");
    assert_eq!(status["world"], "kept", "{status}");
    assert_eq!(status["same_rules"], false);
    assert!(game.carry_waits());

    game.dev_step(9)?;
    assert_eq!(climbed(&game), (12, 15, 6, 9, num(2.0)));
    assert_eq!(
        game.carried_status().expect("a turn")["left_out"],
        json!([])
    );
    game.dev_step(1)?;
    let status = game.carried_status().expect("a turn");
    assert_eq!(
        status["left_out"],
        json!(["these rules have no action Steer.brake, from tick 13"])
    );
    // The first jump already takes the world elsewhere.
    assert_eq!(status["parted_from_recording"], 4);
    assert!(!game.is_carrying());
    // The turn is over, and the world stands on its last tick. A tool that goes on holds the clock
    // by a pause of its own.
    assert!(game.stands_at_the_end() && !game.session.world().authority().state.paused());
    let ended = game.committed_tick();
    game.dev_step(1)?;
    assert!(game.session.world().authority().state.paused());
    assert_eq!(game.committed_tick(), ended + 2);
    assert_eq!(climbed(&game).1, 15);
    Ok(())
}

#[test]
fn a_turn_under_its_own_rules_makes_its_own_world_again() -> Result {
    let run = turn();
    let digests: Vec<_> = run.digests().collect();
    let mut game = game().carry(run)?;
    for (tick, digest) in digests {
        while game.committed_tick() < tick {
            game.dev_step(1)?;
        }
        if tick < 13 {
            assert_eq!(game.digest(), digest, "at tick {tick}");
        }
    }
    let status = game.carried_status().expect("a turn");
    assert_eq!(status["same_rules"], true);
    assert_eq!(status["parted_from_recording"], serde_json::Value::Null);
    assert_eq!(status["played"], 10);
    Ok(())
}

#[test]
fn a_replay_reads_moved_actions_by_name_and_refuses_one_that_went() {
    let mut run = turn();
    run.truncate(12);
    let played = edited()
        .play_run(run)
        .expect("the brake was not worked yet");
    assert_eq!(climbed(&played), (12, 15, 6, 9, num(2.0)));
    let refused = edited()
        .play_run(turn())
        .err()
        .expect("a refusal")
        .to_string();
    assert!(refused.contains("Steer.brake at tick 13"), "{refused}");
}

#[test]
fn a_saved_rule_that_declares_another_action_keeps_the_world_and_what_is_held() -> Result {
    let mut game = game().test()?;
    game.hold(first::Steer::JUMP);
    game.step_ticks(5)?;
    let handoff = game.take_reload_handoff()?;
    let (mut game, outcome) = edited().start_for_reload(handoff)?;
    assert_eq!(outcome.diagnostic, None);
    game.step_ticks(2)?;
    // Still held, and not pressed again.
    assert_eq!(climbed(&game), (7, 2, 1, 7, num(0.0)));
    Ok(())
}

#[test]
fn a_starting_value_that_was_edited_since_starts_the_turn_too() -> Result {
    let feel = |game: &TestGame| -> Result<[Num; 2]> {
        let feel = game.resource::<Feel>()?;
        Ok([feel.lift, feel.drift])
    };
    let mut played = game().test()?;
    // Somebody moved this one, so it belongs to the turn and not to the rules.
    played.panel_edit("feel.drift", &json!(5.0))?;
    played.step()?;
    played.start_recording()?;
    played.step_ticks(4)?;
    let run = played.finish_recording().expect("a turn");

    START.set(4.0);
    let mut game = edited().carry(run)?;
    let settings = game.carried_status().expect("a turn")["settings"].clone();
    let row =
        |recorded: f64, starts: f64| json!({"recorded": recorded, "rules": 4.0, "starts": starts});
    assert_eq!(
        settings,
        json!({"feel.lift": row(3.0, 4.0), "feel.drift": row(5.0, 5.0)})
    );
    for _ in 0..2 {
        // It comes with the turn's first tick, and takes none of its own.
        assert_eq!(
            (game.committed_tick(), feel(&game)?),
            (1, [num(3.0), num(5.0)])
        );
        game.dev_step(1)?;
        assert_eq!(
            (game.committed_tick(), feel(&game)?),
            (2, [num(4.0), num(5.0)])
        );
        game.rewind(1)?;
    }

    // So does what a tool changes while the turn waits.
    game.panel_edit("feel.drift", &json!(7.0))?;
    assert_eq!(game.commit_change()?["waits_for_the_next_tick"], true);
    assert_eq!(game.committed_tick(), 1);
    game.dev_step(1)?;
    assert_eq!(feel(&game)?, [num(4.0), num(7.0)]);
    Ok(())
}

#[test]
fn a_turn_cut_after_an_edit_starts_like_one_recorded_at_the_cut() -> Result {
    for (before, at_cut, expected) in [(3.0, 5.0, 5.0), (5.0, 3.0, 4.0)] {
        let start = |cut: bool| -> Result<Recording> {
            START.set(3.0);
            let mut played = game().test()?;
            played.panel_edit("feel.drift", &json!(before))?;
            played.step()?;
            if cut {
                played.start_recording()?;
            }
            played.panel_edit("feel.drift", &json!(at_cut))?;
            played.step()?;
            let root = played.__take_reload_handoff()?;
            if !cut {
                played.start_recording()?;
            }
            played.step()?;
            let run = played.finish_recording().expect("a recording");
            if cut {
                run.__starting_from(&root)
            } else {
                Ok(run)
            }
        };
        let direct = start(false)?;
        let cut = start(true)?;
        assert_eq!(
            direct.digests().collect::<Vec<_>>(),
            cut.digests().collect::<Vec<_>>()
        );
        START.set(4.0);
        let first = |run: Recording| -> Result<_> {
            let mut game = edited().carry(run)?;
            game.dev_step(1)?;
            let settings = game.resource::<Feel>()?;
            Ok([settings.lift, settings.drift])
        };
        let want = [num(4.0), num(expected)];
        let bytes = serde_json::to_vec(&cut.0).expect("a recording");
        let (last, _) = cut.digests().last().expect("last tick");
        let sent = Recording::from_bytes(&bytes)?.__send(last, "climb", "{}")?;
        let (turn, handoff) = Recording::from_bytes(&sent)?.__receive(0.0)?;
        let sent = Recording::from_bytes(&turn)?.__starting_from(&handoff)?;
        assert_eq!(first(sent)?, want, "received a turn");
        assert_eq!(first(direct)?, want);
        assert_eq!(first(cut)?, want, "before {before}, at cut {at_cut}");
    }
    Ok(())
}

#[test]
fn an_older_handoff_without_an_origin_still_replays() -> Result {
    let mut played = game().test()?;
    played.panel_edit("feel.drift", &json!(5.0))?;
    played.step()?;
    played.start_recording()?;
    let old = played.take_reload_handoff()?;
    let raw = serde_json::to_string(&old).expect("old fields");
    assert!(old.origin.is_none());
    played.step()?;
    let run = played
        .finish_recording()
        .expect("a recording")
        .__starting_from(&raw)?;
    let replayed = game().play_run(run)?;
    assert_eq!(replayed.digest(), played.digest());
    assert_eq!(replayed.resource::<Feel>()?.drift, num(5.0));
    Ok(())
}

#[test]
fn a_handoff_of_another_world_cannot_be_substituted_at_the_same_tick() -> Result {
    let mut recorded = game().test()?;
    recorded.start_recording()?;
    recorded.step()?;
    let mut other = game().test()?;
    other.panel_edit("feel.drift", &json!(5.0))?;
    other.step()?;
    assert_eq!(recorded.committed_tick(), other.committed_tick());
    assert_ne!(recorded.digest(), other.digest());
    let wrong = other.__take_reload_handoff()?;
    let run = recorded.finish_recording().expect("one tick");
    assert!(
        run.__starting_from(&wrong).is_err(),
        "an unrelated image took the recording's digest"
    );
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_refused_file_keeps_the_recording_that_was_under_way() -> Result {
    let root = thrum_test_support::Scratch::new("recorded-branch");
    let mut played = game().test()?;
    played.start_recording()?;
    played.step_ticks(2)?;
    assert!(played.record_to_file(root.path()).is_err());
    played.step()?;
    let run = played.finish_recording().expect("original run");
    assert_eq!(run.first_tick(), 0);
    assert_eq!(run.digests().count(), 4);
    assert_eq!(game().play_run(run)?.digest(), played.digest());
    assert!(played.record_to_file(root.path()).is_err());
    assert!(played.finish_recording().is_none());
    Ok(())
}
#[derive(Component)]
struct Post(i32);

/// What an edit keeps with the world, so that the world of a turn from before it does not fit.
#[derive(Resource, Default)]
struct Added(u32);

fn fenced(added: bool) -> Game {
    let module = "crate::game::recording::carried::tests::first";
    let digest = if added { "added" } else { "first" };
    let game = Game::new("Climb")
        .add(declared(module, digest))
        .component::<Post>()
        .resource(Climb::default())
        .scene(|scene: &mut Scene| {
            scene.on_enter(first::fence);
            scene.rules(first::climb);
        });
    if added {
        game.resource(Added::default())
    } else {
        game
    }
}

#[test]
fn a_scene_entered_again_gives_out_the_same_identities_and_ends_on_the_same_tick() -> Result {
    let posts = |game: &TestGame| -> Vec<_> {
        let mut found = Vec::new();
        crate::runtime::collect_entities(&game.session.world().read(), &mut found);
        let height = |entity| game.get::<Post>(entity).expect("a post").0;
        let posts = found.into_iter().map(|(entity, _)| entity);
        posts.map(|entity| (entity, height(entity))).collect()
    };
    // As a tool records one: the world stands paused, and each tick is stepped.
    let mut played = fenced(false).start_for_tool(None, None)?;
    let stood = posts(&played);
    played.screens.active_mut().restore_tool_hold(Some(false));
    played.pause();
    played.step()?;
    let start = played.__take_reload_handoff()?;
    played.start_recording()?;
    played.dev_step(6)?;
    let run = played.finish_recording().expect("a turn");
    let run = || crate::game::recording::Recording(run.0.clone()).__starting_from(&start);

    let mut kept = fenced(false).carry(run()?)?;
    let mut again = fenced(true).carry(run()?)?;
    let world = again.carried_status().expect("a turn")["world"].clone();
    assert!(
        world
            .as_str()
            .is_some_and(|world| world.starts_with("entered again")),
        "{world}"
    );
    assert_eq!((posts(&kept), posts(&again)), (stood.clone(), stood));
    // The player did not pause it, so their screen does not say so.
    let sees_a_pause = |game: &TestGame| {
        let pause = game.session.world().state().pause.as_ref();
        pause.is_some_and(|pause| pause.shown(game.screens.active().tool_hold()).is_some())
    };
    let from = [kept.committed_tick(), again.committed_tick()];
    for ticks in 1..=8 {
        assert!(!sees_a_pause(&kept) && !sees_a_pause(&again), "{ticks}");
        kept.dev_step(1)?;
        again.dev_step(1)?;
        let played = [
            kept.committed_tick() - from[0],
            again.committed_tick() - from[1],
        ];
        assert_eq!(played, [ticks; 2]);
    }
    assert!(!kept.is_carrying() && !again.is_carrying());
    assert!(
        kept.session.world().authority().state.paused()
            && again.session.world().authority().state.paused()
    );
    Ok(())
}

#[test]
fn the_game_receipts_a_deferred_setting_only_on_its_admitting_tick() -> Result {
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        net::TcpListener,
        time::Duration,
    };
    let mut game = game().carry(turn())?;
    let tick = game.committed_tick();
    assert!(game.carry_waits());
    let local = TcpListener::bind("127.0.0.1:0").unwrap();
    game.__dev_connect(local.local_addr().unwrap())?;
    let (mut client, _) = local.accept().unwrap();
    client
        .set_read_timeout(Some(Duration::from_millis(10)))
        .unwrap();
    writeln!(
        client,
        "{}",
        json!({"request":"set_setting","id":43,"key":"feel.drift","value":7.0,"base_rev":0})
    )
    .unwrap();
    writeln!(
        client,
        "{}",
        json!({"request":"set_setting","id":44,"key":"feel.drift","value":6.0,"base_rev":0})
    )
    .unwrap();
    // The host pumps between frames. The two requests and a single reply can each
    // span several TCP reads, even on loopback.
    let mut client = BufReader::new(client);
    let mut answer = |game: &mut TestGame| {
        let mut line = Vec::new();
        thrum_test_support::wait::until("live setting receipt", Duration::from_secs(3), || {
            assert!(game.__dev_pump());
            match client.read_until(b'\n', &mut line) {
                Ok(0) => panic!("game closed the live link"),
                Ok(_) => {
                    let row = serde_json::from_slice::<serde_json::Value>(&line).unwrap();
                    line.clear();
                    row.get("id").is_some().then_some(row)
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    None
                }
                Err(error) => panic!("live link read failed: {error}"),
            }
        })
    };
    let stale = answer(&mut game);
    assert_eq!(stale["id"], 44, "the first must wait for admission");
    assert!(stale["error"].is_string());
    assert_eq!(game.committed_tick(), tick);
    game.dev_step(1)?;
    let admitted = answer(&mut game);
    assert_eq!(admitted["id"], 43);
    assert_eq!(admitted["result"]["accepted"], 7.0);
    assert_eq!(admitted["result"]["applied_tick"], tick + 1);
    assert_eq!(admitted["result"]["new_rev"], 1);
    assert_eq!(game.resource::<Feel>()?.drift, num(7.0));
    Ok(())
}
