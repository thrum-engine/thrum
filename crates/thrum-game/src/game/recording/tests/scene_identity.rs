use crate::{RulesModule, prelude::*};

#[test]
fn the_recorded_scene_name_selects_only_one_scene() {
    let first = {
        #[derive(Scene, Default)]
        struct Gate;
        fn left(_: &mut Scene<Gate>) {}
        left
    };
    let second = {
        #[derive(Scene, Default)]
        struct Gate;
        fn right(_: &mut Scene<Gate>) {}
        right
    };
    let game = Game::new("Doors").scene(first).scene(second);
    let Err(error) = game.test() else {
        panic!("requesting the second scene could replay as the first");
    };
    assert!(error.to_string().contains("Gate"), "{error}");

    let twice = Game::new("Doors").scene(first).scene(first);
    assert!(twice.test().is_err());
}

mod left {
    use crate::prelude::*;
    #[derive(Scene, Default)]
    pub(super) struct Gate;
}
mod right {
    use crate::prelude::*;
    #[derive(Scene, Default)]
    pub(super) struct Gate;
}

fn select(mut request: Request<'_>) {
    request.scene(right::Gate);
}

fn doors(revision: &'static str) -> Game {
    Game::new("Doors")
        .add(RulesModule::declared(
            module_path!(),
            "crate::game::recording::tests::scene_identity",
            Some(revision),
            None,
            (None, None, "thrum-game", None),
        ))
        .scene(|scene: &mut Scene| {
            scene.accepts::<left::Gate>();
            scene.accepts::<right::Gate>();
            scene.each_frame(select);
        })
        .scene(|_: &mut Scene<left::Gate>| {})
        .scene(|_: &mut Scene<right::Gate>| {})
}

#[test]
fn a_screen_request_and_a_restart_find_the_same_qualified_scene() -> Result {
    let mut live = doors("before").test()?;
    live.start_recording()?;
    live.screen().advance(seconds(0.016))?;
    live.step()?;
    assert!(live.in_scene::<right::Gate>());
    let run = live.finish_recording().unwrap();
    let bytes = serde_json::to_vec(&run.0).unwrap();
    let entry =
        crate::game::session::handoff::Restart::at_current(live.session.world().state()).unwrap();
    for revision in ["before", "after"] {
        let replay = doors(revision).play_run(crate::Recording::from_bytes(&bytes)?)?;
        assert!(replay.in_scene::<right::Gate>());
        assert!(!replay.in_scene::<left::Gate>());
        let resolved = entry.resolve(replay.definition.program()).unwrap();
        assert!(resolved.any().is::<right::Gate>());
    }
    Ok(())
}

#[cfg(feature = "dev")]
#[test]
fn the_turn_keeps_its_scene_when_new_rules_cannot_keep_its_world() -> Result {
    #[derive(Resource, Default)]
    struct Added(u32);
    let next = || doors("after").resource(Added::default());
    let mut live = doors("before").test_in(right::Gate)?;
    live.step()?;
    let origin = live.__take_reload_handoff()?;
    live.start_recording()?;
    live.step()?;
    let run = live.finish_recording().expect("a recording");
    assert!(run.starts_from_image());
    let bytes = serde_json::to_vec(&run.0).expect("a turn");
    let cut = crate::Recording::from_bytes(&bytes)?.__starting_from(&origin)?;
    let cut = next().carry(cut)?;
    assert!(cut.in_scene::<right::Gate>(), "cut recording");
    let direct = next().carry(run)?;
    assert!(
        direct.in_scene::<right::Gate>(),
        "recorded directly at the cut"
    );
    Ok(())
}
