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
        #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
        trial_settings: std::collections::BTreeMap::new(),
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

#[track_caller]
fn spatial_game(game: Game) {
    face(&game, false, false);
    game.test().unwrap().step().unwrap();
}

#[test]
fn the_web_set_keeps_declared_types_even_when_the_game_has_no_values_of_them() {
    use crate::{Body3d, Commands, Emit, Events, MyOffer, Offers, Phase, Physics3d, Res};
    #[derive(crate::Event)]
    struct Launch(Option<Body3d>);
    #[derive(crate::Command)]
    struct Target(Option<Physics3d>);
    #[derive(crate::Resource)]
    struct Current(Option<Physics3d>);
    #[derive(Scene, Default)]
    struct Menu(Option<Physics3d>);
    #[derive(Phase)]
    enum Stage {
        Ready,
        Running(Option<Physics3d>),
    }
    fn send(mut out: Emit<'_, Launch>) {
        out.send(Launch(None));
    }
    fn hear(_: Events<'_, Launch>) {}
    fn target(_: Commands<'_, Target>) {}
    fn offer(_: Offers<'_, Current>) {}
    fn show(_: MyOffer<'_, Current>) {}
    fn choices() -> [Current; 1] {
        [Current(None)]
    }
    fn optional(_: Option<Res<'_, Current>>) {}
    fn phase(_: Option<Phase<'_, Stage>>) {}

    spatial_game(Game::new("Event").scene(|s: &mut Scene| s.rules((send, hear))));
    spatial_game(Game::new("Command").scene(|s: &mut Scene| s.rules(target)));
    spatial_game(Game::new("Offer").scene(|s: &mut Scene| s.rules(offer)));
    spatial_game(Game::new("Deal").scene(|s: &mut Scene| s.deals(choices)));
    spatial_game(Game::new("Optional").scene(|s: &mut Scene| s.rules(optional)));
    spatial_game(Game::new("Optional frame").scene(|s: &mut Scene| s.each_frame(optional)));
    spatial_game(Game::new("Frame offer").scene(|s: &mut Scene| s.each_frame(show)));
    spatial_game(Game::new("Frame events").scene(|s: &mut Scene| s.each_frame(hear)));
    spatial_game(Game::new("Menu").scene(|_: &mut Scene<Menu>| {}));
    spatial_game(Game::new("Phase").scene(|s: &mut Scene| s.phases(Stage::Running(None))));
    spatial_game(Game::new("Optional phase").scene(|s: &mut Scene| s.rules(phase)));
    spatial_game(Game::new("Optional frame phase").scene(|s: &mut Scene| s.each_frame(phase)));
}

#[test]
fn an_event_keeps_its_types_without_requesting_a_spatial_index() {
    use crate::{
        __derive::{Param, ParameterList},
        Emit, Events,
    };
    #[derive(crate::Event)]
    struct Launch(Option<crate::Body3d>);
    #[derive(crate::Event)]
    struct Score(u32);
    fn send(mut out: Emit<'_, Score>) {
        out.send(Score(1));
    }
    fn hear(_: Events<'_, Score>) {}
    let mut list = ParameterList::default();
    Emit::<Launch>::describe("send", &mut list);
    assert!(list.0.has_spatial_data());
    assert!(!list.0.uses_space3d());
    let mut list = ParameterList::default();
    Events::<Launch>::describe("hear", &mut list);
    assert!(list.0.has_spatial_data());
    assert!(!list.0.uses_space3d());

    let flat = Game::new("Score").scene(|s: &mut Scene| s.rules((send, hear)));
    let answer: serde_json::Value = serde_json::from_str(&flat.__face()).unwrap();
    assert_eq!(answer["is_3d"], false);
}

#[test]
fn the_web_set_keeps_save_values_and_readers_without_changing_slot_bytes() {
    use crate::{
        Body3d, Kept, Physics3d, Query, Res, Restored, Save, Slot, Space3d,
        definition::save::SlotBytes,
    };
    #[derive(Save, Default)]
    struct Stored(Option<Physics3d>);
    #[derive(Save)]
    struct Previous(Kept<Body3d>);
    #[derive(Save)]
    #[save(version = 2, from = Previous)]
    struct Migrated(u8);
    impl From<Previous> for Migrated {
        fn from(_: Previous) -> Self {
            Self(0)
        }
    }
    #[derive(Save)]
    #[save(version = 2)]
    struct Flat(u8);
    // The version 2 slot for one byte, recorded before export checked saved types.
    const BEFORE: &[u8] = b"THRUMSV1\
        \x02\x00\x00\x00\xf4\x0e\x0e\x40\x30\x81\xb7\x9d\x64\x69\x4c\xf5\
        \x60\xf4\x95\xc6\xcc\x5a\x52\xaf\x64\x49\x82\xf0\x03";
    const _: () = {
        assert!(<Migrated as crate::SaveType>::__SPATIAL);
        assert!(!<Flat as crate::SaveType>::__SPATIAL);
        assert!(<Migrated as crate::SaveType>::LAYOUT == 0xc695_f460_f54c_6964_9db7_8130_400e_0ef4);
    };
    fn start(_: Restored<'_, Stored>) {}
    fn stored() -> Stored {
        Stored(None)
    }
    fn previous() -> Previous {
        Previous(Kept::none())
    }
    fn migrated() -> Migrated {
        Migrated(1)
    }
    fn record(_: Query<'_, &Body3d>) -> Flat {
        Flat(1)
    }
    fn checkpoint() -> Flat {
        Flat(2)
    }
    fn active(_: Option<Res<'_, Stored>>) -> bool {
        true
    }
    fn occupied(_: Space3d<'_>) -> bool {
        true
    }
    fn scene(_: &mut Scene) {}

    spatial_game(Game::new("Saved").saved::<Stored>(Slot::AUTO).scene(scene));
    spatial_game(
        Game::new("Profile")
            .profile::<Stored>(Slot::AUTO)
            .scene(scene),
    );
    spatial_game(Game::new("Capture").save(stored).scene(scene));
    spatial_game(Game::new("Kept").save(previous).scene(scene));
    spatial_game(Game::new("Migrated").save(migrated).scene(scene));
    spatial_game(Game::new("Capture query").save(record).scene(scene));
    spatial_game(
        Game::new("Capture condition")
            .save_if(checkpoint, active)
            .scene(scene),
    );
    spatial_game(
        Game::new("Capture space")
            .save_if(checkpoint, occupied)
            .scene(scene),
    );
    spatial_game(Game::new("Restore").scene(|s: &mut Scene| s.on_enter(start)));
    let flat = Game::new("Flat capture").save(checkpoint).scene(scene);
    let answer: serde_json::Value = serde_json::from_str(&flat.__face()).unwrap();
    assert_eq!(answer["is_3d"], false);
    assert_eq!(SlotBytes::encode(&Flat(3)).unwrap().0, BEFORE);
    assert_eq!(SlotBytes::encode(&Migrated(3)).unwrap().0, BEFORE);
}

#[test]
fn a_reader_of_the_compiled_level_selects_the_right_web_set_without_a_camera() {
    fn level(_: crate::Level3d<'_>) {}
    fn flat(_: crate::Level2d<'_>) {}
    spatial_game(Game::new("Reader").scene(|s: &mut Scene| s.rules(level)));
    spatial_game(Game::new("Glyph").scene(|s: &mut Scene| {
        s.tiles(crate::Tileset::new("stone").spawns('X', level));
    }));
    let game = Game::new("Flat").scene(|s: &mut Scene| s.rules(flat));
    let answer: serde_json::Value = serde_json::from_str(&game.__face()).unwrap();
    assert_eq!(answer["is_3d"], false);
}

#[test]
fn the_web_set_checks_only_the_active_tile_callbacks() {
    use crate::{Body3d, Physics3d, Query, Res, Resource, Space3d, Tileset};
    #[derive(Resource)]
    struct Current(Option<Physics3d>);
    fn query(_: Query<'_, &Body3d>) {}
    fn space(_: Space3d<'_>) {}
    fn optional(_: Option<Res<'_, Current>>) {}
    fn build(tiles: Tileset) -> Game {
        Game::new("Tile inputs").scene(|s: &mut Scene| s.tiles(tiles))
    }

    for tiles in [
        Tileset::new("stone").spawns('X', query),
        Tileset::new("stone").spawns('X', space),
        Tileset::new("stone").spawns('X', optional),
    ] {
        spatial_game(build(tiles));
    }
    let flat = build(Tileset::new("stone").spawns('X', space).spawns('X', || ()));
    let answer: serde_json::Value = serde_json::from_str(&flat.__face()).unwrap();
    assert_eq!(answer["is_3d"], false);
}

#[cfg(feature = "multiplayer")]
#[test]
fn the_web_set_includes_the_lobby_checkpoint_before_any_save_is_loaded() {
    use crate::{Lobby, Physics3d, Save, SaveType, Slot};
    #[derive(Save)]
    struct Saved(Option<Physics3d>);
    #[derive(Save)]
    struct Plain(u32);
    #[derive(Scene)]
    struct Arena;
    fn game<T: SaveType>() -> Game {
        Game::new("Continue")
            .lobby(Lobby::standard().starts(Arena).continues::<T>(Slot::AUTO))
            .scene(|_: &mut Scene<Arena>| {})
    }

    face(&game::<Saved>(), false, false);
    let answer: serde_json::Value = serde_json::from_str(&game::<Plain>().__face()).unwrap();
    assert_eq!(answer["is_3d"], false);
}

#[test]
fn the_web_set_checks_the_types_returned_by_player_and_tile_spawns() {
    use crate::{Body3d, Component, Spawn, Tileset, Transform2d};
    #[derive(Component)]
    struct Marker(Option<Body3d>);
    fn actor() -> impl Spawn {
        (Transform2d::at(0, 0), Marker(None))
    }
    fn flat() -> impl Spawn {
        (Transform2d::at(0, 0),)
    }
    #[derive(Scene)]
    struct Journey;
    spatial_game(
        Game::new("Tile output")
            .scene(|s: &mut Scene| s.tiles(Tileset::new("stone").spawns('X', actor))),
    );
    // The destination alone selects the web set, before any character
    // exists. Registering Marker here would hide a missing spawn result.
    spatial_game(
        Game::new("Choose a character")
            .scene(|_: &mut Scene| {})
            .scene(|s: &mut Scene<Journey>| {
                s.players().spawn(actor);
            }),
    );
    // Entering that scene also needs a column for the character to write.
    spatial_game(
        Game::new("Player output")
            .component::<Marker>()
            .scene(|s: &mut Scene| {
                s.players().spawn(actor);
            }),
    );
    let flat = Game::new("Character").scene(|s: &mut Scene| {
        s.players().spawn(flat);
    });
    let answer: serde_json::Value = serde_json::from_str(&flat.__face()).unwrap();
    assert_eq!(answer["is_3d"], false);
}

#[test]
fn the_web_set_includes_prefab_inputs_and_edits_nested_under_children() {
    use crate::{
        __derive::Declaration, Body3d, Component, Prefab, PrefabDef, Spawn, Tileset, Transform2d,
    };
    #[derive(Component)]
    struct Marker(Option<Body3d>);
    static FOX: Declaration =
        Declaration::new("fox", module_path!(), "FOX", Prefab::<()>::__requirement());
    static DEN: Declaration =
        Declaration::new("den", module_path!(), "DEN", Prefab::<()>::__requirement());
    const ANIMAL: Prefab = Prefab::__declared(&FOX);
    const HOME: Prefab = Prefab::__declared(&DEN);
    fn given() -> impl Spawn {
        ANIMAL.with(Marker(None)).at(0, 0)
    }
    fn added() -> impl Spawn {
        ANIMAL.at(0, 0).with(Marker(None))
    }
    fn nested() -> impl Spawn {
        ANIMAL.at(0, 0).child((Marker(None),))
    }
    fn with_child(child: impl Spawn) -> Game {
        Game::new("House")
            .prefab(ANIMAL, ())
            .prefab(HOME, PrefabDef::new(()).child(child))
            .scene(|_: &mut Scene| {})
    }
    fn with_tile(tiles: Tileset) -> Game {
        Game::new("Tile")
            .prefab(ANIMAL, ())
            .prefab(HOME, ())
            .scene(|s: &mut Scene| s.tiles(tiles))
    }
    crate::__library_load_scope(|| {
        FOX.__register();
        DEN.__register();
        spatial_game(with_child(given()));
        spatial_game(with_child(added()));
        spatial_game(with_child(nested()));
        spatial_game(with_tile(Tileset::new("stone").spawns('X', given)));
        spatial_game(with_tile(Tileset::new("stone").spawns('X', added)));
        spatial_game(with_tile(Tileset::new("stone").spawns('X', nested)));
        let flat = with_child(ANIMAL.at(0, 0).child((Transform2d::at(0, 0),)));
        let answer: serde_json::Value = serde_json::from_str(&flat.__face()).unwrap();
        assert_eq!(answer["is_3d"], false);
    });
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
        .scene(|_: &mut Scene| {});
    face(&game, false, true);
}

#[test]
fn terrain_in_content_keeps_the_spatial_sdk_without_water_or_a_camera() {
    use crate::{__derive::IdDeclaration, Id, List, Terrain};

    type Rows<T> = ([List<T, 2>; 1], u32);
    #[derive(Content)]
    struct Heights(Option<Vec<Rows<Terrain>>>);
    // Terrain has its own check with a different signature.
    #[derive(Content)]
    enum Ridge {
        Ground(Terrain),
    }
    #[derive(Content)]
    enum Region {
        Next(Id<Region>),
        Ridge(Heights),
    }
    #[derive(Content)]
    struct Route(Id<Region>);
    #[derive(Content)]
    struct Flat(Option<Vec<Rows<u32>>>);
    #[derive(crate::Component)]
    struct Marker(Option<crate::Body3d>);
    #[derive(Content)]
    struct Building(crate::Prefab<Marker>);

    fn read(_: Content<'_, Region>) {}
    fn world<T: crate::ContentType>() -> Game {
        Game::new("Atlas")
            .content::<T>("regions")
            .scene(|_: &mut Scene| {})
    }

    face(&world::<Region>(), false, false);
    face(&world::<Route>(), false, false);
    face(&world::<Ridge>(), false, false);
    face(&world::<Building>(), false, false);
    face(
        &Game::new("Rules").scene(|s: &mut Scene| s.rules(read)),
        false,
        false,
    );
    face(
        &Game::new("Screen").scene(|s: &mut Scene| s.each_frame(read)),
        false,
        false,
    );

    crate::__library_load_scope(|| {
        static REGION: IdDeclaration =
            IdDeclaration::new::<Region>("ridge", module_path!(), "RIDGE");
        REGION.register();
        face(&Game::new("IDs").scene(|_: &mut Scene| {}), false, false);
    });
    let flat: serde_json::Value = serde_json::from_str(&world::<Flat>().__face()).unwrap();
    assert_eq!(flat["is_3d"], false);
    assert_eq!(flat["uses_weather"], false);
    assert_eq!(flat["uses_water"], false);
}

#[test]
fn the_web_set_follows_an_absent_content_id_without_sources_or_constants() {
    use crate::{Id, Res, Resource, Terrain};

    #[derive(Content)]
    struct Region(Option<Terrain>);
    #[derive(Resource)]
    struct Current(Option<Id<Region>>);
    #[derive(Content)]
    struct Flat(Option<Id<Flat>>);
    #[derive(Resource)]
    struct Selection(Option<Id<Flat>>);

    fn optional(_: Option<Res<'_, Current>>) {}
    fn scene(_: &mut Scene) {}

    crate::__library_load_scope(|| {
        spatial_game(Game::new("Atlas").resource(Current(None)).scene(scene));
        spatial_game(Game::new("Rules").scene(|s: &mut Scene| s.rules(optional)));
        spatial_game(Game::new("Screen").scene(|s: &mut Scene| s.each_frame(optional)));

        let flat = Game::new("Map").resource(Selection(None)).scene(scene);
        let answer: serde_json::Value = serde_json::from_str(&flat.__face()).unwrap();
        assert_eq!(answer["is_3d"], false);
        assert_eq!(answer["uses_weather"], false);
        assert_eq!(answer["uses_water"], false);
        flat.test().unwrap().step().unwrap();
    });
}

#[test]
fn a_content_id_follows_prefab_fields_and_continues_past_a_cycle() {
    use crate::{Component, Id, List, PerPlayer, Prefab, Resource, Terrain};

    #[derive(Content)]
    struct Building(Prefab<Marker>);
    #[derive(Component)]
    struct Marker(Option<Id<Building>>, Option<Id<Region>>);
    #[derive(Content)]
    struct Region(Terrain);
    type Stops = (u32, [Option<Id<Building>>; 2]);
    #[derive(Resource, Default)]
    struct Routes(List<Stops, 4>);

    fn scene(_: &mut Scene) {}

    // Building points back to itself through Marker. Region follows that edge.
    crate::__library_load_scope(|| {
        spatial_game(Game::new("Columns").component::<Marker>().scene(scene));
        spatial_game(
            Game::new("Routes")
                .resource(PerPlayer::<Routes>::default())
                .scene(scene),
        );
    });
}

#[test]
fn the_web_set_follows_saved_content_ids_including_older_kept_components() {
    use crate::{Component, Id, Kept, Save, Slot, Terrain, definition::save::SlotBytes};

    #[derive(Content)]
    struct Region(Option<Terrain>);
    #[derive(Save, Default)]
    struct Saved(Option<Id<Region>>);
    #[derive(Component)]
    struct Marker(Option<Id<Region>>);
    #[derive(Save)]
    struct Mixed(Kept<crate::Transform2d>, Saved);
    #[derive(Save)]
    struct Previous(Kept<Marker>);
    #[derive(Save)]
    #[save(version = 2, from = Previous)]
    struct Migrated(u8);
    impl From<Previous> for Migrated {
        fn from(_: Previous) -> Self {
            Self(0)
        }
    }

    fn scene(_: &mut Scene) {}
    fn mixed() -> Mixed {
        Mixed(Kept::none(), Saved(None))
    }
    fn checkpoint() -> Migrated {
        Migrated(1)
    }
    // Following the declaration leaves the module-independent layout and payload unchanged.
    const CANONICAL: &[u8] = b"THRUMSV1\
        \x01\x00\x00\x00\x07\xe6\xa3\x02\x51\x29\x67\x58\xb0\x77\x81\xb4\
        \x39\x66\x78\x3b\x9e\xf5\x64\xe8\xd8\xb6\xb9\x70\x01\x08\x75\xaa\
        \xac\xbd\x7a\x81\x70\x4f\xd9\x83\x96\x77\x03\x3e\x0e";
    // The original content declaration included thrum::game::tests in the layout.
    // These are the old encoder's bytes, independent of today's compatibility reader.
    const WITH_PATH: &[u8] = b"THRUMSV1\
        \x01\x00\x00\x00\x8e\x82\x01\x2b\xa8\x71\x7a\x55\x0d\x3f\x9f\x91\
        \x4c\x6e\xa7\xdc\x76\xf4\x26\x22\x56\xd8\x37\x72\x01\x08\x75\xaa\
        \xac\xbd\x7a\x81\x70\x4f\xd9\x83\x96\x77\x03\x3e\x0e";

    crate::__library_load_scope(|| {
        spatial_game(Game::new("Saved").saved::<Saved>(Slot::AUTO).scene(scene));
        spatial_game(Game::new("Mixed").save(mixed).scene(scene));
        spatial_game(Game::new("Previous").save(checkpoint).scene(scene));
    });
    let value = Saved(Some(crate::test_id("ridge")));
    assert_eq!(SlotBytes::encode(&value).unwrap().0, CANONICAL);

    let mut game = Game::new("Older progress")
        .saved::<Saved>(Slot::AUTO)
        .scene(scene)
        .test_setup()
        .with_content("ridge", Region(None))
        .with_save_bytes(Slot::AUTO, WITH_PATH.to_vec())
        .start()
        .unwrap();
    assert_eq!(game.saved::<Saved>().unwrap(), &value);
    let at_entry = game.save_bytes(Slot::AUTO).unwrap().unwrap();
    assert_eq!(at_entry, WITH_PATH);
    game.step().unwrap();
    let confirmed = game.save_bytes(Slot::AUTO).unwrap().unwrap();
    assert_eq!(confirmed, CANONICAL);
    assert_eq!(&at_entry[..12], &confirmed[..12]);
    assert_eq!(&at_entry[36..], &confirmed[36..]);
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
