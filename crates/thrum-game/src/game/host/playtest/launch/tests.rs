//! A requested trial uses the same controls as the running game.
use super::{Game, Playtest, Settings};
use crate::{Data, Num, Result, Scene, ids::Epoch, settings::SettingValue};
use serde_json::json;

#[derive(Data, Default, Copy)]
enum Difficulty {
    #[default]
    Easy,
    VeryHard,
}

#[derive(crate::Settings)]
struct Tuning {
    #[slider(0..=10000, default = 5000, step = 100)]
    force: Num,
    #[slider(-1.0..=2.0, default = 0.0, step = 0.1)]
    drift: Num,
    #[slider(0.0..=1.0, default = 0.0, step = 0.0001)]
    gain: Num,
    #[slider(-2.0..=2.0, default = 1.0)]
    speed: Num,
    #[slider(-10000.0..=1.0, default = 0.0, step = 0.001)]
    offset: Num,
    #[slider(-0.7..=0.7, default = 0.0)]
    tilt: Num,
    #[choice]
    difficulty: Difficulty,
}

fn game() -> Game {
    Game::new("Trials")
        .settings::<Tuning>()
        .scene(|_: &mut Scene| {})
}

#[test]
fn no_trial_may_repair_a_requested_setting() -> Result {
    let source = game();
    let trials = game().trials(Epoch::Canonical)?;
    for (field, value) in [
        ("force", 10_005.0),
        ("force", 10_000.000_1),
        ("tilt", 0.700_000_01),
        ("tilt", -0.700_000_01),
        ("force", 9_995.0),
        ("force", 9_999.9),
        ("force", 9_999.999),
        ("offset", 0.000_4),
        ("gain", 0.000_05),
        ("gain", 0.000_14),
        ("drift", -0.300_5),
        ("speed", -2.000_1),
    ] {
        let key = format!("tuning.{field}");
        // The first valid entry must be discarded when a later one
        // fails, even when the same worker serves the next seed.
        let asked = Settings::from([
            ("tuning.difficulty".into(), json!("VeryHard")),
            (key.clone(), json!(value)),
        ]);
        let offered = source.with_settings(&asked);
        let started = trials.start_play(&mut Playtest::bare(1), &asked, None, false);
        assert!(offered.is_err(), "offered {key}={value}");
        assert!(started.is_err(), "started {key}={value}");
        for error in [offered.err().unwrap(), started.err().unwrap()] {
            let why = error.to_string();
            assert!(
                why.contains(&key) && why.contains("The nearest is"),
                "{why}"
            );
        }
    }
    let fresh = trials.start_play(&mut Playtest::bare(1), &Settings::new(), None, false)?;
    assert_eq!(fresh.resource::<Tuning>()?.difficulty, Difficulty::Easy);
    Ok(())
}

#[test]
fn legal_trial_steps_round_trip_from_the_panel_and_the_worker() -> Result {
    let source = game();
    let trials = game().trials(Epoch::Canonical)?;
    for drift in [-1.0, -0.3, 0.0, 0.3, 1.3, 2.0] {
        let asked = Settings::from([
            ("tuning.force".into(), json!(10_000)),
            ("tuning.drift".into(), json!(drift)),
            ("tuning.gain".into(), json!(0.000_2)),
            ("tuning.speed".into(), json!(-1.234_5)),
            (
                "tuning.tilt".into(),
                json!(if drift < 0.0 { -0.7 } else { 0.7 }),
            ),
            ("tuning.difficulty".into(), json!("VeryHard")),
        ]);
        let (_, offered) = source.with_settings(&asked)?;
        let canonical: Settings = asked
            .keys()
            .map(|key| (key.clone(), offered.value(key).unwrap().json()))
            .collect();
        let launch = |asked| trials.start_play(&mut Playtest::bare(4), asked, None, false);
        let world = launch(&asked)?;
        let tuning = world.resource::<Tuning>()?;
        assert_eq!(tuning.force, 10_000);
        assert_eq!(tuning.difficulty, Difficulty::VeryHard);
        assert_eq!(world.digest(), launch(&canonical)?.digest());
    }
    Ok(())
}

#[test]
fn dragging_still_snaps_and_existing_choice_names_and_indices_still_read() -> Result {
    let mut game = game().test()?;
    for (asked, held) in [(9_995.0, 10_000), (10_005.0, 10_000), (-15.0, 0)] {
        game.screen().edit_setting("tuning.force", asked)?;
        game.step()?;
        assert_eq!(game.resource::<Tuning>()?.force, held);
    }
    let panel = game.screen().settings_panel()?;
    for name in [json!("VeryHard"), json!("Very hard"), json!(1)] {
        assert_eq!(
            panel.stored("tuning.difficulty", &name)?,
            SettingValue::Choice(1)
        );
    }
    assert_eq!(
        panel.stored("tuning.force", &json!(9_995))?,
        SettingValue::Number(9_995.0)
    );
    assert_eq!(
        panel.stored("tuning.force", &json!(10_005))?,
        SettingValue::Number(10_000.0)
    );
    Ok(())
}

#[derive(crate::Resource, Default)]
struct AtEntry(Num, Difficulty);

mod rules {
    use super::{AtEntry, Tuning};
    #[expect(clippy::needless_pass_by_value, reason = "rule inputs are loans")]
    pub(super) fn note(tuning: crate::Res<'_, Tuning>, mut start: crate::ResMut<'_, AtEntry>) {
        *start = AtEntry(tuning.force, tuning.difficulty);
    }
}

fn options() -> Game {
    Game::new("Trial options")
        .add(crate::RulesModule::declared(
            module_path!(),
            "crate::game::host::playtest::launch::tests::rules",
            Some("note"),
            None,
            (None, None, "thrum-game", None),
        ))
        .options::<Tuning>()
        .resource(AtEntry::default())
        .scene(|scene: &mut Scene| scene.on_enter(rules::note))
}

#[test]
fn variant_changes_one_recorded_option_before_entry_and_replays_its_image() -> Result {
    use super::Hands;
    let scratch = thrum_test_support::Scratch::new("trial-variants");
    let file = scratch.join("options.json");
    std::fs::write(
        &file,
        r#"{"tuning.force":7000,"tuning.difficulty":"VeryHard"}"#,
    )
    .unwrap();
    let mut live = options().test_setup().settings_file(&file).start()?;
    assert_eq!(
        live.resource::<AtEntry>()?,
        AtEntry(7000.into(), Difficulty::VeryHard)
    );
    live.start_recording()?;
    live.step()?;
    let run = scratch.join("hands.thrum-rec");
    live.finish_recording().unwrap().write(&run)?;
    let trials = options().trials(Epoch::Canonical)?;
    for (settings, force) in [
        (Settings::new(), 7000),
        (Settings::from([("tuning.force".into(), json!(9000))]), 9000),
        (Settings::new(), 7000),
    ] {
        let hands = Hands::read(&run)?;
        let mut world =
            trials.start_play(&mut Playtest::bare(17), &settings, Some(&hands), true)?;
        assert_eq!(
            world.resource::<AtEntry>()?,
            AtEntry(force.into(), Difficulty::VeryHard)
        );
        world.start_recording()?;
        let mut inputs = hands.play(&world);
        assert!(inputs.step(&mut world)?);
        let recording = world.finish_recording().unwrap();
        assert_eq!(recording.0.image.is_some(), !settings.is_empty());
        let again = options().play_run(recording)?;
        assert_eq!(again.digest(), world.digest());
    }
    Ok(())
}
