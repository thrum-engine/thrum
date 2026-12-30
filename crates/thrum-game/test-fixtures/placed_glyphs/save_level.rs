#![expect(
    clippy::needless_pass_by_value,
    reason = "SDK rule parameters are passed by value"
)]

use super::rules;
use thrum::{TestGame, prelude::*};

const GROUND: Layer = Layer::new("ground");

prefabs! {
    const COIN: Prefab = "coin";
    const MOTH: Prefab = "moth";
}

#[derive(Content)]
struct Maps {
    map: Tilemap,
}
#[derive(Scene, Default)]
struct Level;
#[derive(Component)]
struct Coin;
#[derive(Component)]
struct Moth;

#[derive(Save)]
struct Old;
#[derive(Save)]
#[save(version = 2, from = Old)]
struct Progress {
    coins: Kept<Transform2d>,
}

impl From<Old> for Progress {
    fn from(_: Old) -> Self {
        Self {
            coins: Kept::none(),
        }
    }
}

fn capture(keep: Keep<'_>) -> Progress {
    Progress {
        coins: keep.all(COIN),
    }
}

fn load(maps: Content<'_, Maps>, mut level: LevelMut2d<'_>) {
    level.load(&maps.get(test_id("room")).map);
}

fn respawn(restored: Restored<'_, Progress>, mut entities: Entities<'_>) {
    if let Some(value) = restored.get() {
        entities.respawn(value);
    }
}

fn together(
    maps: Content<'_, Maps>,
    level: LevelMut2d<'_>,
    restored: Restored<'_, Progress>,
    entities: Entities<'_>,
) {
    load(maps, level);
    respawn(restored, entities);
}

fn left_to_load(
    maps: Content<'_, Maps>,
    level: LevelMut2d<'_>,
    restored: Restored<'_, Progress>,
    entities: Entities<'_>,
) {
    respawn(restored, entities);
    load(maps, level);
}

pub(super) fn register(game: Game) -> Game {
    game.prefab(COIN, (Coin,)).prefab(MOTH, (Moth,))
}

#[derive(Scene, Default)]
struct Landing {
    broken: bool,
}

#[derive(Params)]
struct Building<'t> {
    level: LevelMut2d<'t>,
    entities: Entities<'t>,
}

fn between_maps(
    maps: Content<'_, Maps>,
    restored: Restored<'_, Progress>,
    mut build: Building<'_>,
) {
    let room = &maps.get(test_id("room")).map;
    build.level.load(room);
    if let Some(value) = restored.get() {
        build.entities.respawn(value);
    }
    build.level.add_tiles(room, vec2(4, 0));
}

fn require_identity(landing: Res<'_, Landing>, mut level: LevelMut2d<'_>) {
    if landing.broken {
        level.add_tiles(&Tilemap::from_rows(["o"]), Vec2::ZERO);
    }
}

fn tiles() -> Tileset {
    Tileset::new("stone")
        .solid('#', GROUND)
        .spawns('o', COIN)
        .spawns('m', MOTH)
}

fn setup(one_rule: bool, late: bool) -> thrum::TestSetup {
    Game::new("Keep the authored level")
        .prefab(COIN, (Coin,))
        .prefab(MOTH, (Moth,))
        .prefab(rules::CRATE, (Transform2d::ORIGIN,))
        .save(capture)
        .scene(move |scene: &mut Scene<Level>| {
            scene.accepts::<Level>();
            scene.accepts::<Landing>();
            scene.tiles(tiles());
            if late {
                scene.on_enter(left_to_load);
            } else if one_rule {
                scene.on_enter(together);
            } else {
                scene.on_enter((load, respawn));
            }
        })
        .scene(|scene: &mut Scene<Landing>| {
            // The same map spawns a different prefab for m in this scene.
            scene.tiles(tiles().spawns('m', COIN));
            scene.on_enter((between_maps, require_identity));
        })
        .test_setup()
        .with_content(
            "rooftops",
            rules::LevelRecord {
                tiles: Tilemap::from_rows([" "]),
                amount: 0,
            },
        )
        .with_content(
            "room",
            Maps {
                map: Tilemap::from_rows(["oom", "###"]),
            },
        )
}

fn remove_coin(game: &mut TestGame) -> Result {
    let coin = game
        .find::<With<Coin>>()
        .into_iter()
        .next()
        .expect("map yielded coins");
    game.despawn(coin).map(drop)
}

fn enter_with_another_meaning_for_the_same_glyph() -> Result {
    let mut game = setup(true, false).start()?;
    assert_eq!(game.count::<With<Moth>>(), 1);
    game.run(|mut scenes: Scenes<'_>| scenes.go_to(Landing { broken: false }))?;
    game.step()?;
    assert!(game.in_scene::<Landing>());
    assert_eq!(game.level2d().piece_count(), 2);
    assert_eq!(game.count::<With<Coin>>(), 6);
    assert_eq!(game.count::<With<Moth>>(), 0);
    Ok(())
}

fn restore_between_maps() -> Result {
    let mut game = setup(true, false).start()?;
    remove_coin(&mut game)?;
    let survivor = game.get::<Transform2d>(game.single::<With<Coin>>()?)?;
    let kept = game.save::<Progress>()?;
    game.restore(Landing { broken: true }, kept)?;
    assert!(matches!(game.save_status(Slot::AUTO),
            SaveStatus::Failed(why) if why.contains("no identity")));
    assert!(game.in_scene::<Level>());
    assert_eq!(game.level2d().piece_count(), 1);
    assert_eq!(game.count::<With<Moth>>(), 1);
    assert_eq!(
        game.get::<Transform2d>(game.single::<With<Coin>>()?)?,
        survivor
    );

    let kept = game.save::<Progress>()?;
    game.restore(Landing { broken: false }, kept)?;
    assert!(game.in_scene::<Landing>());
    assert_eq!(game.level2d().piece_count(), 2);
    assert_eq!(game.count::<With<Moth>>(), 0);
    let coins = game
        .find::<With<Coin>>()
        .into_iter()
        .map(|coin| game.get::<Transform2d>(coin).map(|pose| pose.position))
        .collect::<Result<Vec<_>>>()?;
    assert_eq!(
        coins,
        [
            survivor.position,
            vec2(4.5, 1.5),
            vec2(5.5, 1.5),
            vec2(6.5, 1.5)
        ]
    );

    let admitted = game.digest();
    game.rewind(1)?;
    assert!(game.in_scene::<Level>());
    assert_eq!(game.level2d().piece_count(), 1);
    assert_eq!(game.count::<With<Coin>>(), 1);
    assert!(game.replay_next()?);
    assert_eq!(game.digest(), admitted);
    assert_eq!(game.count::<With<Coin>>(), 4);
    assert_eq!(game.count::<With<Moth>>(), 0);
    Ok(())
}

pub(super) fn prove() -> Result {
    enter_with_another_meaning_for_the_same_glyph()?;
    restore_between_maps()?;
    for one_rule in [true, false] {
        let mut game = setup(one_rule, false).start()?;
        remove_coin(&mut game)?;
        let survivor = game.get::<Transform2d>(game.single::<With<Coin>>()?)?;
        let kept = game.save::<Progress>()?;
        game.restore(Level, kept)?;
        assert_eq!(game.count::<With<Coin>>(), 1);
        assert_eq!(game.count::<With<Moth>>(), 1);
        assert_eq!(
            game.get::<Transform2d>(game.single::<With<Coin>>()?)?,
            survivor
        );
        let move_down = game
            .level2d()
            .move_shape(survivor.position, &Collider2d::circle(0.25), vec2(0, -3))
            .on(GROUND);
        assert!(move_down.blocked(), "the map floor survived");
        remove_coin(&mut game)?;
        let all_collected = game.save::<Progress>()?;
        game.restore(Level, all_collected)?;
        assert_eq!(game.count::<With<Coin>>(), 0);
        assert_eq!(game.count::<With<Moth>>(), 1);
        game.restore(Level, Progress::from(Old))?;
        assert_eq!(game.count::<With<Coin>>(), 2);

        let mut late = setup(one_rule, true).start()?;
        let kept = Progress {
            coins: Kept::none(),
        };
        late.restore(Level, kept)?;
        assert_eq!(late.count::<With<Coin>>(), 2);
    }
    Ok(())
}
