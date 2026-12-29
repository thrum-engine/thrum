//! A proposed label becomes visible when its edit commits in this run.

use super::DevEdit;
use crate::{Game, Layer, Resource, Result, Scene};
#[test]
fn refusing_a_layer_edit_does_not_change_what_another_game_reads() -> Result {
    #[derive(Resource)]
    struct Surface {
        layer: Layer,
        strength: u32,
    }
    let name = String::from("a refused layer in a different game");
    let layer = Layer::new(&name);
    let other = Game::new("Reader")
        .resource(Surface { layer, strength: 8 })
        .scene(|_: &mut Scene| {})
        .test()?;
    let read = |game: &crate::TestGame| -> Result<serde_json::Value> {
        let authority = game.session.world().authority();
        authority
            .state
            .dev_resource("Surface")?
            .0
            .read_field(&["layer".into()], &authority.layers)
    };
    let before = read(&other)?;
    assert!(before.as_str().unwrap().starts_with("unnamed "), "{before}");
    let mut game = Game::new("Edit")
        .resource(Surface {
            layer: Layer::new("default"),
            strength: 1,
        })
        .scene(|_: &mut Scene| {})
        .test()?;
    let request = serde_json::json!({"layer": name, "strength": "not a number"});
    assert!(game.dev_resource_edit("Surface", &[], &request).is_err());
    assert_eq!(game.resource::<Surface>()?.layer, Layer::new("default"));
    assert_eq!(
        read(&other)?,
        before,
        "a refused edit exposed a label in a second game"
    );
    let edit = DevEdit::Resource {
        name: "Surface".into(),
        field: vec!["layer".into()],
        value: serde_json::json!(name),
    };
    drop(game.prepare_recorded_edit(&edit)?);
    assert_eq!(layer.word(&game.session.world().authority().layers), before);
    game.dev_pause()?;
    game.dev_admit(edit)?;
    assert_eq!(read(&game)?, name);
    assert_eq!(read(&other)?, before);
    Ok(())
}

#[test]
fn an_edit_that_fails_on_a_retired_entity_discards_its_labels() -> Result {
    #[derive(crate::Component)]
    struct Ground(Layer);
    let build = || {
        Game::new("Ground")
            .add(crate::RulesModule::declared(
                module_path!(),
                "crate::game::dev::layer_tests",
                Some("ground"),
                None,
                (None, None, "thrum", None),
            ))
            .component::<Ground>()
            .scene(|_: &mut Scene| {})
    };
    let mut recorded = build().test()?;
    recorded.start_recording()?;
    recorded.step_ticks(2)?;
    let mut game = build().carry(recorded.finish_recording().unwrap())?;
    let ground = game.spawn((Ground(Layer::new("default")),))?;
    assert!(game.carry_waits());
    let name = "layer proposed for a retired entity";
    let receipt = game.dev_admit(DevEdit::Component {
        entity: format!("{:x}", ground.0),
        name: "Ground".into(),
        field: vec!["0".into()],
        value: name.into(),
    })?;
    assert_eq!(receipt["waits_for_the_next_tick"], true);
    assert!(game.despawn(ground)?);
    let digest = game.digest();
    let tick = game.committed_tick();
    let result = game.dev_step(1);
    let label = Layer::new(name).word(&game.session.world().authority().layers);
    assert!(
        result.is_err(),
        "a carried edit outlived its entity: {result:?}, tick {}, label {label}",
        game.committed_tick()
    );
    assert_eq!(digest, game.digest());
    assert_eq!(tick, game.committed_tick());
    assert!(label.starts_with("unnamed "), "{label}");
    game.dev_step(1)?;
    assert!(
        Layer::new(name)
            .word(&game.session.world().authority().layers)
            .starts_with("unnamed ")
    );
    Ok(())
}

#[test]
fn a_recorded_nested_layer_is_published_only_when_the_tick_commits() -> Result {
    #[derive(Resource)]
    struct Surface {
        layers: Option<[Layer; 1]>,
    }
    let build = || {
        Game::new("Surface")
            .add(
                crate::RulesModule::declared(
                    module_path!(),
                    "crate::game::dev::layer_tests",
                    Some("surface"),
                    None,
                    (None, None, "thrum", None),
                )
                .__with_layers(&["source label"]),
            )
            .resource(Surface { layers: None })
            .scene(|_: &mut Scene| {})
    };
    let mut game = build().test()?;
    let before = game.session.world().authority().layers.clone();
    assert_eq!(Layer::new("source label").word(&before), "source label");
    let name = "recorded nested layer";
    game.start_recording()?;
    game.dev_admit(DevEdit::Resource {
        name: "Surface".into(),
        field: vec!["layers".into()],
        value: serde_json::json!([name]),
    })?;
    assert_eq!(game.committed_tick(), 1);
    let replayed = build().play_run(game.finish_recording().unwrap())?;
    assert_eq!(replayed.digest(), game.digest());
    for current in [&game, &replayed] {
        let world = current.dev_world()?;
        let surface = world["resources"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(key, _)| key.ends_with("Surface"))
            .unwrap()
            .1;
        assert_eq!(surface["layers"][0], name);
        assert_eq!(
            current.resource::<Surface>()?.layers,
            Some([Layer::new(name)])
        );
    }
    assert!(Layer::new(name).word(&before).starts_with("unnamed "));
    Ok(())
}
