use crate::{Game, Resource, Result, Scene};
#[derive(Resource)]
struct Score {
    points: u32,
}
#[derive(Scene)]
struct Evening;

#[test]
fn a_live_prefab_edit_uses_the_compiled_catalog_after_loading() -> Result {
    use crate::{__derive::Declaration, Prefab};
    static COIN: Declaration = Declaration::new(
        "blue_coin",
        module_path!(),
        "COIN",
        Prefab::<()>::__requirement(),
    );
    static FOREIGN: Declaration = Declaration::new(
        "other_coin",
        module_path!(),
        "FOREIGN",
        Prefab::<()>::__requirement(),
    );
    #[derive(Resource)]
    struct Reward {
        item: Prefab,
        pending: Option<[Prefab; 1]>,
    }
    let game = crate::__library_load_scope(|| {
        COIN.__register();
        let coin = Prefab::<()>::__declared(&COIN);
        let game = Game::new("A reward")
            .prefab(coin, ())
            .resource(Reward {
                item: coin,
                pending: None,
            })
            .scene(|_: &mut Scene| {})
            .test()?;
        game.dev_resource_edit("Reward", &["item".into()], &serde_json::json!("blue_coin"))?;
        Ok::<_, crate::Error>(game)
    })?;
    let edit =
        || game.dev_resource_edit("Reward", &["item".into()], &serde_json::json!("blue_coin"));
    edit()?;
    crate::__library_load_scope(|| {
        FOREIGN.__register();
        edit()?;
        game.dev_resource_edit(
            "Reward",
            &["pending".into()],
            &serde_json::json!(["blue_coin"]),
        )?;
        assert!(
            game.dev_resource_edit("Reward", &["item".into()], &serde_json::json!("other_coin"))
                .is_err()
        );
        Ok(())
    })
}

fn scoring() -> Game {
    Game::new("Playback")
        .add(crate::RulesModule::declared(
            module_path!(),
            "crate::game::dev::paused_edit_tests",
            Some("ordering"),
            None,
            (None, None, "thrum", None),
        ))
        .resource(Score { points: 2 })
        .scene(|_: &mut Scene| {})
}

fn change_score() -> super::Request {
    super::Request::SetResource {
        name: "Score".into(),
        field: vec!["points".into()],
        value: serde_json::json!(9),
    }
}

#[test]
fn a_live_edit_cannot_steal_a_tick_from_recorded_input() -> Result {
    let mut game = scoring().test()?;
    game.start_recording()?;
    game.pause();
    game.step()?;
    game.unpause();
    game.step()?;
    let expected = game.digest();
    let recording = game.finish_recording().unwrap();
    let mut replay = scoring().open_recording(recording)?;
    for tick in 0..=2 {
        let before = replay.digest();
        let refused = replay.dev_request(37 + tick, change_score()).is_err();
        let points = replay.resource::<Score>()?.points;
        assert!(
            refused,
            "edit at {tick} reached tick {} with {points} points",
            replay.committed_tick()
        );
        assert_eq!(points, 2);
        assert_eq!((replay.committed_tick(), replay.digest()), (tick, before));
        let report = replay.dev_status_value();
        assert_eq!(report["can_edit_world"], false);
        assert_eq!(report["can_edit_shared"], false);
        if tick < 2 {
            replay.replay_commit()?;
        }
    }
    assert_eq!(replay.digest(), expected);
    Ok(())
}

#[test]
fn a_completed_headless_play_hands_input_back_to_the_caller() -> Result {
    let mut game = scoring().test()?;
    game.start_recording()?;
    game.step()?;
    let mut solo = scoring().play_run(game.finish_recording().unwrap())?;
    solo.dev_request(42, change_score())?;
    assert_eq!(
        (solo.committed_tick(), solo.resource::<Score>()?.points),
        (2, 9)
    );
    solo.dev_request(43, super::Request::Step { ticks: 1 })?;
    assert_eq!(solo.committed_tick(), 3);
    Ok(())
}

#[cfg(feature = "multiplayer")]
#[test]
fn session_mode_alone_determines_the_tool_endpoint() -> Result {
    use crate::save::params::ScreenSaveRole;
    let mut game = scoring().test()?;
    game.session.join_match(false);
    assert!(
        matches!(
            game.session.match_screen(),
            Some(crate::player::MatchScreen::Loading)
        ),
        "a joining guest must not appear solo to the screen"
    );
    assert!(matches!(
        game.session.network().connection.state,
        crate::SessionState::Joining { .. }
    ));
    let guest = game.dev_status_value();
    assert_eq!(guest["role"], "guest");
    assert_eq!(guest["windowed_host"], false);
    assert_eq!(guest["can_edit_world"], false);
    assert!(matches!(
        game.session.screen_save_role(),
        ScreenSaveRole::WindowlessMatch
    ));
    game.session.join_match(true);
    assert!(matches!(
        game.session.screen_save_role(),
        ScreenSaveRole::Guest
    ));
    assert!(!game.session.hosts_match());
    game.session.host_match(false);
    assert!(matches!(
        game.session.match_screen(),
        Some(crate::player::MatchScreen::NoWindow)
    ));
    assert!(matches!(
        game.session.screen_save_role(),
        ScreenSaveRole::WindowlessMatch
    ));
    assert!(game.session.hosts_match());
    game.session.host_match(true);
    assert!(matches!(
        game.session.screen_save_role(),
        ScreenSaveRole::Local
    ));
    assert!(matches!(
        game.session.match_screen(),
        Some(crate::player::MatchScreen::Seated(player)) if player==crate::Player::FIRST
    ));
    assert!(matches!(
        game.session.network().connection.state,
        crate::SessionState::Hosting { .. }
    ));
    let host = game.dev_status_value();
    assert_eq!(host["role"], "host");
    assert_eq!(host["windowed_host"], true);
    assert_eq!(host["can_edit_world"], true);
    #[cfg(thrum_play)]
    {
        assert_eq!(game.session.leave_match(), Vec::<u64>::new());
        assert_eq!(game.dev_status_value()["role"], "solo");
        assert!(game.session.match_screen().is_none());
        assert!(matches!(
            game.session.network().connection.state,
            crate::SessionState::Alone
        ));
        assert!(!game.session.hosts_match());
    }
    Ok(())
}

#[test]
fn one_tool_step_and_one_clock_step_share_the_same_recorded_input() -> Result {
    let build = || {
        Game::new("Recorded controls")
            .add(crate::RulesModule::declared(
                module_path!(),
                "crate::game::dev::paused_edit_tests",
                Some("recorded_controls"),
                None,
                (None, None, "thrum", None),
            ))
            .scene(|_: &mut Scene| {})
    };
    let mut original = build().test()?;
    original.start_recording()?;
    original.pause();
    original.step()?;
    let paused = original.digest();
    original.unpause();
    original.step()?;
    let finished = original.digest();
    let mut replay = build().open_recording(original.finish_recording().unwrap())?;

    replay.dev_request(37, super::Request::Step { ticks: 1 })?;
    assert_eq!(replay.committed_tick(), 1);
    assert!(
        replay.session.world().state().paused(),
        "tool stepped the live controls while a recorded pause was due"
    );
    assert_eq!(replay.digest(), paused);
    replay.replay_commit()?;
    assert_eq!(replay.committed_tick(), 2);
    assert_eq!(replay.digest(), finished);
    assert!(replay.session.replay_finished());
    replay.dev_request(38, super::Request::Step { ticks: 2 })?;
    assert_eq!((replay.committed_tick(), replay.digest()), (2, finished));
    Ok(())
}

#[test]
fn carried_field_edits_patch_the_admitting_world_and_refuse_a_retired_target() -> Result {
    #[derive(crate::Component)]
    struct Ground {
        grip: u32,
        depth: u32,
    }
    let build = || {
        Game::new("Ground")
            .add(crate::RulesModule::declared(
                module_path!(),
                "crate::game::dev::paused_edit_tests",
                Some("ground"),
                None,
                (None, None, "thrum", None),
            ))
            .component::<Ground>()
            .scene(|_: &mut Scene| {})
    };
    let mut recorded = build().test()?;
    recorded.start_recording()?;
    recorded.step_ticks(3)?;
    let mut game = build().carry(recorded.finish_recording().unwrap())?;
    let ground = game.spawn((Ground { grip: 1, depth: 2 },))?;
    let change = |grip: u32| super::DevEdit::Component {
        entity: format!("{:x}", ground.0),
        name: "Ground".into(),
        field: vec!["grip".into()],
        value: grip.into(),
    };
    assert!(game.carry_waits());
    let reply = game.dev_admit(change(7))?;
    assert_eq!(reply["waits_for_the_next_tick"], true);
    assert!(game.dev_admit(change(8)).is_err(), "only one pending edit");
    game.set(ground, Ground { grip: 1, depth: 19 })?;
    game.dev_step(1)?;
    let value = game.get::<Ground>(ground)?;
    assert_eq!(
        (value.grip, value.depth),
        (7, 19),
        "only the requested field changes"
    );
    game.dev_admit(change(11))?;
    assert!(game.despawn(ground)?);
    let before = (game.committed_tick(), game.digest());
    assert!(game.dev_step(1).is_err());
    assert_eq!((game.committed_tick(), game.digest()), before);
    game.dev_step(1)?;
    assert_eq!(
        game.committed_tick(),
        before.0 + 1,
        "the bad edit was consumed once"
    );
    Ok(())
}

#[test]
fn manual_and_scene_edits_replace_the_held_page() -> Result {
    let mut game = Game::new("Paused")
        .resource(Score { points: 2 })
        .scene(|_: &mut Scene| {})
        .scene(|_: &mut Scene<Evening>| {})
        .test()?;
    game.step()?;
    let tick = game.session.world().tick();
    let start = game.session.world().runtime().timeline();
    game.run(|mut score: crate::ResMut<'_, Score>| score.points += 7)?;
    assert_eq!(game.session.world().tick(), tick);
    assert_eq!(game.session.world().runtime().timeline(), start + 1);
    assert!(game.session.world().runtime().has_current_publication());
    assert_eq!(game.session.world().latest().unwrap().previous_id(), None);
    assert!(game.rewind(1).is_err());
    assert_eq!(game.resource::<Score>()?.points, 9);
    game.go_to(Evening)?;
    assert_eq!(game.session.world().runtime().timeline(), start + 2);
    assert_eq!(game.session.world().tick(), tick);
    assert!(game.session.world().runtime().has_current_publication());
    assert_eq!(game.session.world().latest().unwrap().previous_id(), None);
    Ok(())
}

#[test]
fn a_tool_hold_shows_the_same_player_pause_to_each_local_screen() -> Result {
    use crate::prelude::*;
    use std::sync::{Arc, Mutex};

    fn player_pawn() -> impl Spawn {
        (Transform2d::ORIGIN,)
    }

    let samples = Arc::new(Mutex::new(Vec::new()));
    let owner = Arc::new(Mutex::new(None));
    let build = || {
        let log = Arc::clone(&samples);
        let turn_on = Arc::clone(&owner);
        Game::new("One switch")
            .add(crate::RulesModule::declared(
                module_path!(),
                "crate::game::dev::paused_edit_tests",
                Some("one_switch"),
                None,
                (None, None, "thrum", None),
            ))
            .local_players(LocalPlayers::up_to(2))
            .scene(move |scene: &mut Scene| {
                scene.players().spawn(player_pawn);
                scene.split(Split::per_player());
                let log = Arc::clone(&log);
                let turn_on = Arc::clone(&turn_on);
                scene.each_frame(move |me: Me, pause: Pause<'_>| {
                    let mut request = turn_on.lock().unwrap();
                    if *request == Some(me.player()) {
                        pause.on();
                        *request = None;
                    }
                    log.lock().unwrap().push((me.player(), pause.by()));
                });
            })
    };
    let mut game = build().test()?;
    game.start_recording()?;
    game.screen().key(Key::D, true);
    game.step()?;
    game.screen().advance(seconds(0.016))?;
    let pad = game.plug_in_pad();
    for button in [Pad::START, Pad::SOUTH] {
        game.pad(pad).press(button);
        game.step()?;
        game.screen().advance(seconds(0.016))?;
    }
    let players: Vec<_> = game.players().iter().collect();
    assert_eq!(players.len(), 2);
    for switch in [None, Some(players[0]), Some(players[1])] {
        game.unpause();
        game.step()?;
        if let Some(player) = switch {
            game.request_pause_for(player, crate::runtime::PauseAsk::Switch(true));
            game.step()?;
        }
        game.dev_pause()?;
        assert!(game.session.world().state().paused());
        samples.lock().unwrap().clear();
        game.screen().picture(true)?;
        assert_eq!(
            *samples.lock().unwrap(),
            [(players[0], switch), (players[1], switch)]
        );
        game.dev_resume()?;
    }
    // Either seat can turn the game's switch on while a tool holds the clock.
    for step in [false, true] {
        for &player in &players {
            game.unpause();
            game.step()?;
            game.dev_pause()?;
            *owner.lock().unwrap() = Some(player);
            game.screen().advance(seconds(0.016))?;
            assert_eq!(*owner.lock().unwrap(), None);
            if step {
                let clock = |game: &crate::TestGame| {
                    game.session
                        .world()
                        .state()
                        .tick_number(game.committed_tick())
                };
                let before = clock(&game);
                game.dev_step(1)?;
                assert_eq!(clock(&game), before + 1);
            }
            game.dev_resume()?;
            game.step()?;
            samples.lock().unwrap().clear();
            game.screen().picture(true)?;
            assert_eq!(
                *samples.lock().unwrap(),
                [(players[0], Some(player)), (players[1], Some(player))],
                "after {player:?} paused while held, step={step}"
            );
        }
    }
    let replay = build().play_run(game.finish_recording().unwrap())?;
    assert_eq!(replay.digest(), game.digest());
    let pause = replay.session.world().state().pause.as_ref();
    assert_eq!(pause.and_then(|state| state.by), Some(players[1]));
    Ok(())
}

#[test]
fn a_structural_edit_on_a_held_page_removes_the_entity_once() -> Result {
    #[derive(crate::Component)]
    struct Chip(u32);
    let mut game = Game::new("Paused")
        .component::<Chip>()
        .scene(|_: &mut Scene| {})
        .test()?;
    let pawn = game.spawn((Chip(3),))?;
    game.dev_pause()?;
    let edit = super::DevEdit::Despawn {
        entity: format!("{:x}", pawn.0),
    };
    let tick = game.session.world().tick();
    let start = game.session.world().runtime().timeline();
    game.dev_admit(edit.clone())?;
    assert!(!game.alive(pawn));
    assert!(game.dev_admit(edit).is_err());
    assert_eq!(game.session.world().tick(), tick);
    assert_eq!(game.session.world().runtime().timeline(), start + 1);
    assert_eq!(game.session.world().latest().unwrap().previous_id(), None);
    Ok(())
}

#[test]
fn a_tool_can_replace_a_field_between_ticks_without_spending_an_input() -> Result {
    let mut game = Game::new("Paused")
        .resource(Score { points: 2 })
        .scene(|_: &mut Scene| {})
        .test()?;
    game.dev_pause()?;
    let tick = game.session.world().tick();
    let start = game.session.world().runtime().timeline();
    let change = |field: &str| super::DevEdit::Resource {
        name: "Score".into(),
        field: vec![field.into()],
        value: 38.into(),
    };
    assert!(game.dev_admit(change("missing")).is_err());
    assert_eq!(game.session.world().runtime().timeline(), start);
    game.dev_admit(change("points"))?;
    assert_eq!(game.resource::<Score>()?.points, 38);
    assert_eq!(game.session.world().tick(), tick);
    assert_eq!(game.session.world().runtime().timeline(), start + 1);
    assert!(game.session.world().runtime().has_current_publication());
    assert_eq!(game.session.world().latest().unwrap().previous_id(), None);
    assert!(game.rewind(1).is_err());
    Ok(())
}
