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
