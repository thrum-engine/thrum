use crate::{RulesModule, prelude::*};

#[test]
fn one_recorded_setting_group_has_one_reader() {
    // Every control has a different key and the resources have different
    // schemas. A recording looks up the group by its published type name.
    let game = {
        #[derive(Settings)]
        struct Pair {
            #[toggle]
            music: bool,
        }
        Game::new("Mix groups").settings::<Pair>()
    };
    let game = {
        #[derive(Settings)]
        struct Pair {
            #[toggle]
            voices: bool,
        }
        game.settings::<Pair>()
    };
    let Err(error) = game.scene(|_: &mut Scene| {}).test() else {
        panic!("editing pair.voices made a recording its own build could not play");
    };
    let message = error.to_string();
    assert!(
        message.contains("Pair") && message.contains("setting"),
        "{message}"
    );
}

mod first {
    use crate::prelude::*;
    #[derive(Settings)]
    pub(super) struct Pair {
        #[toggle]
        pub(super) music: bool,
    }
}
mod second {
    use crate::prelude::*;
    #[derive(Settings)]
    pub(super) struct Pair {
        #[toggle]
        pub(super) voices: bool,
    }
}

#[test]
fn a_screen_edit_replays_into_the_same_qualified_group() -> Result {
    let build = |revision: &'static str| {
        Game::new("Mix groups")
            .add(RulesModule::declared(
                module_path!(),
                "crate::game::recording::tests::setting_identity",
                Some(revision),
                None,
                (None, None, "thrum-game", None),
            ))
            .settings::<first::Pair>()
            .settings::<second::Pair>()
            .scene(|_: &mut Scene| {})
    };
    let mut live = build("one").test()?;
    live.start_recording()?;
    live.screen().edit_setting("pair.voices", true)?;
    live.step()?;
    let run = live.finish_recording().unwrap();
    let bytes = serde_json::to_vec(&run.0).unwrap();
    assert!(live.resource::<second::Pair>()?.voices);
    for revision in ["one", "two"] {
        let replay = build(revision).play_run(crate::Recording::from_bytes(&bytes)?)?;
        assert!(replay.resource::<second::Pair>()?.voices);
        assert!(!replay.resource::<first::Pair>()?.music);
        assert_eq!(live.digest(), replay.digest());
    }
    Ok(())
}
