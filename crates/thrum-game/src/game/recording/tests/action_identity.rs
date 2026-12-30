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
fn a_recorded_press_from_the_original_epoch_replays_from_entry_and_image() -> Result {
    for from_image in [false, true] {
        let description = game::<Steer>();
        let first = (description.first)();
        let (definition, launch) = description.compile(first, ids::Epoch::Original)?;
        let mut live = definition.start(
            launch,
            0,
            crate::game::DEFAULT_HISTORY,
            &crate::game::restart::Entry::Ordinary,
        )?;
        if from_image {
            live.press(Steer::TALK);
            live.step()?;
        }
        live.start_recording()?;
        live.press(Steer::JUMP);
        live.step()?;
        let run = live.finish_recording().unwrap();
        assert_eq!(run.0.image.is_some(), from_image);
        // Old action maps wrote the declaration IDs, including in an image's input part.
        let now = serde_json::to_string(&run.0).unwrap();
        let earlier = now.replace("\"epoch\":\"1\",", "").replace(
            &format!("\"value\":{}", Button::SCHEMA_ID),
            &format!("\"value\":{}", Button::FORMER_SCHEMA_ID),
        );
        assert!(earlier.contains(&format!("\"value\":{}", Button::FORMER_SCHEMA_ID)));
        let replay = game::<Steer>().play_run(Recording::from_bytes(earlier.as_bytes())?)?;
        assert_eq!(replay.digest(), live.digest());
    }
    Ok(())
}

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
#[test]
fn trial_hands_refuse_the_same_vanished_action_as_replay() -> Result {
    use crate::game::host::recording::Hands;
    let root = thrum_test_support::Scratch::new("trial-input-map");
    let file = root.join("sample.thrum-rec");
    let expected = lost_button()?;
    for roll in [false, true] {
        recorded(roll)?.write(&file)?;
        let mut world = game::<Steer>().test()?;
        let mut hands = Hands::read(&file)?.play(&world);
        if roll {
            let why = hands
                .step(&mut world)
                .expect_err("Roll became Talk in a trial");
            assert_eq!(why.to_string(), expected);
            assert_eq!(world.committed_tick(), 0);
        } else {
            assert!(hands.step(&mut world)?);
            assert!(!hands.step(&mut world)?);
            assert_eq!(world.committed_tick(), 1);
        }
    }
    Ok(())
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
