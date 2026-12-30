use crate::{Content, Game, LevelMut3d, Scene, Sky, Water, Weather};

#[test]
fn one_program_serves_two_worlds_with_opposite_conditions_and_private_loans() {
    use crate::prelude::*;
    use std::sync::Arc;
    fn shared<T: Send + Sync>() {}
    #[derive(Resource)]
    struct Meter(u32);
    #[derive(Resource)]
    struct Gate(bool);

    let described = Game::new("Two worlds")
        .resource(Meter(0))
        .resource(Gate(true))
        .scene(|scene: &mut Scene| {
            scene.rules(
                (
                    |mut gate: ResMut<'_, Gate>| gate.0 = false,
                    |mut meter: ResMut<'_, Meter>| meter.0 += 1,
                )
                    .when(|gate: Res<'_, Gate>| gate.0),
            );
        });
    shared::<crate::frame::FrameTable>();
    shared::<crate::frame::FrameCallback>();
    shared::<crate::execution::Invocation<()>>();
    shared::<crate::execution::Condition>();
    shared::<crate::execution::Rule>();
    shared::<crate::execution::program::Program>();
    shared::<crate::game::host::handle::GameDefinition>();

    let entry = super::restart::Entry::Ordinary;
    let value = (described.first)();
    let (definition, launch) = described.compile(value, entry.epoch()).unwrap();
    let other = crate::game::host::description::Launch {
        #[cfg(feature = "dev")]
        diagnostics: crate::fault::Diagnostics::default(),
        value: Arc::clone(&launch.value),
        overrides: Vec::new(),
        setup: super::save::Setup::default(),
        crew: None,
        mode: crate::game::session::SessionMode::Solo,
    };
    let mut open = definition
        .start(launch, 1, super::DEFAULT_HISTORY, &entry)
        .unwrap();
    let mut shut = definition
        .start(other, 2, super::DEFAULT_HISTORY, &entry)
        .unwrap();
    assert!(Arc::ptr_eq(&open.definition, &shut.definition));
    // A second host of the same program can observe a different publication.
    // Its manifest change must not evict the first host's still-current rigs.
    let first = thrum_asset::Head {
        epoch: 7,
        generation: 1,
        manifest: thrum_asset::ContentHash::of(b"first"),
    };
    let other = thrum_asset::Head {
        epoch: 7,
        generation: 2,
        manifest: thrum_asset::ContentHash::of(b"other"),
    };
    let opening = open.screens.active().asset_cache().publication(first);
    let switching = shut.screens.active().asset_cache().publication(other);
    assert!(Arc::ptr_eq(
        &opening,
        &open.screens.active().asset_cache().publication(first)
    ));
    assert!(Arc::ptr_eq(
        &switching,
        &shut.screens.active().asset_cache().publication(other)
    ));
    for run in [&open, &shut] {
        assert!(Arc::ptr_eq(
            run.definition.program(),
            &run.session.world().authority().program
        ));
    }
    assert!(std::ptr::eq(
        open.session.world().runtime().schedule(),
        shut.session.world().runtime().schedule()
    ));
    shut.set_resource(Gate(false)).unwrap();
    std::thread::scope(|scope| {
        let other = scope.spawn(move || {
            for _ in 0..50 {
                shut.step().unwrap();
                assert_eq!(shut.resource::<Meter>().unwrap().0, 0);
                shut.rewind(1).unwrap();
            }
        });
        for _ in 0..50 {
            open.step().unwrap();
            assert_eq!(open.resource::<Meter>().unwrap().0, 1);
            open.rewind(1).unwrap();
        }
        other.join().unwrap();
    });
}

fn face(game: &Game, weather: bool, water: bool) {
    let face: serde_json::Value = serde_json::from_str(&game.__face()).expect("game face");
    assert_eq!(face["is_3d"], true);
    assert_eq!(face["uses_weather"], weather);
    assert_eq!(face["uses_water"], water);
}

#[test]
fn the_export_keeps_three_dimensions_when_a_rule_uses_them_without_a_camera() {
    #[derive(crate::Resource)]
    struct Spawn {
        active: Option<[crate::Body3d; 2]>,
    }
    fn count(_: crate::Query<'_, &crate::Body3d>) {}
    fn stands(_: crate::Space3d<'_>) {}
    let game = Game::new("Server").scene(|scene: &mut Scene| scene.rules(stands));
    face(&game, false, false);
    face(
        &Game::new("Server").scene(|scene: &mut Scene| scene.rules(count)),
        false,
        false,
    );
    face(
        &Game::new("Server")
            .component::<crate::Collider3d>()
            .scene(|_: &mut Scene| {}),
        false,
        false,
    );
    face(
        &Game::new("River").scene(|scene: &mut Scene| scene.weather(Weather::fair())),
        true,
        false,
    );
    face(
        &Game::new("Physics")
            .resource(Spawn { active: None })
            .scene(|_: &mut Scene| {}),
        false,
        false,
    );
    let flat = Game::new("Sprite").scene(|scene: &mut Scene| scene.rules(crate::physics::step));
    let answer: serde_json::Value = serde_json::from_str(&flat.__face()).expect("game face");
    assert_eq!(answer["is_3d"], false);
}

#[test]
fn the_face_covers_inactive_scenes_and_never_plays_a_level_to_choose_its_renderer() {
    #[derive(Scene)]
    struct Storm;
    fn fill(mut level: LevelMut3d<'_>) {
        level.pour(Water::lake((4, 2)));
        panic!("export ran a rule");
    }
    let fixed = |scene: &mut Scene| scene.sky(Sky::clear().over_clouds(5.0));
    face(&Game::new("Cloud sea").scene(fixed), false, false);
    face(
        &Game::new("Weather")
            .scene(fixed)
            .scene(|scene: &mut Scene<Storm>| {
                scene.sky(Sky::clear());
                scene.weather(Weather::fair());
            }),
        true,
        false,
    );
    face(
        &Game::new("Pond").scene(|scene: &mut Scene| {
            fixed(scene);
            scene.on_enter(fill);
        }),
        false,
        true,
    );
}

#[test]
fn a_water_content_field_is_a_declaration_even_without_a_pour_call_or_content_files() {
    #[derive(Content)]
    enum Feature {
        Dry,
        Stream(Option<Vec<(Water, u32)>>),
    }
    let game = Game::new("Content")
        .content::<Feature>("features")
        .scene(|scene: &mut Scene| scene.sky(Sky::clear()));
    face(&game, false, true);
}

impl crate::TestGame {
    pub(crate) fn test_state(&self) -> &crate::runtime::AuthorityState {
        self.session.world().state()
    }
    pub(crate) fn test_program(&self) -> &crate::execution::program::Program {
        self.definition.program()
    }

    pub(crate) fn stored_paths(&self) -> usize {
        self.session
            .world()
            .candidate()
            .derived
            .space
            .lock()
            .expect("motion scratch")
            .path_count()
    }
}

#[test]
fn view_cameras_are_opt_in_published_components() -> crate::Result {
    use crate::{Camera3d, Seconds, Transform3d, View3d, ViewName, data::Stored};
    let room = |scene: &mut Scene| {
        scene.camera(Camera3d::default());
    };
    let old = Game::new("Ordinary").scene(room).test()?;
    assert!(
        !old.screens
            .active()
            .published()
            .slots()
            .page()
            .bind::<Stored<View3d>>()
            .is_selected()
    );
    let mut game = Game::new("Room").component::<View3d>().scene(room).test()?;
    let view = View3d::new(ViewName::new("gate"))
        .every(Seconds::ZERO)
        .mirrored();
    let entity = game.spawn((Transform3d::ORIGIN, view))?;
    game.step()?;
    let slots = game.screens.active().published().slots();
    let handle = slots.handle(entity.stable()).unwrap();
    assert_eq!(
        slots
            .page()
            .bind::<Stored<View3d>>()
            .current(handle)
            .unwrap()
            .0,
        view
    );
    Ok(())
}
