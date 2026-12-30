//! The order belongs to a single attempted tick, including all of its rules.

use crate::prelude::*;

#[derive(Content)]
struct Room(Tilemap);

#[test]
fn placement_counts_only_admitted_maps_and_starts_again_on_retry_and_replay() -> Result {
    let mut game = Game::new("One order per attempt")
        .scene(|scene: &mut Scene| {
            scene.level_shapes(2);
            scene.tiles(Tileset::new("stone").solid('#', Layer::new("floor")));
            scene.rules((
                |maps: Content<'_, Room>, mut level: LevelMut2d<'_>| {
                    assert_eq!(level.order.current(), 0);
                    level.load(&maps.get(test_id("room")).0);
                },
                |maps: Content<'_, Room>, mut level: LevelMut2d<'_>| {
                    assert_eq!(level.order.current(), 1);
                    level.add_tiles(&maps.get(test_id("room")).0, vec2(3, 0));
                    assert_eq!(level.order.current(), 2);
                },
            ));
        })
        .test_setup()
        .with_content("room", Room(Tilemap::from_rows(["#"])))
        .start()?;

    game.step()?;
    let before = game.digest();
    let error = game
        .run(|maps: Content<'_, Room>, mut level: LevelMut2d<'_>| {
            let map = &maps.get(test_id("room")).0;
            assert_eq!(level.order.current(), 0);
            level.load(map);
            level.add_tiles(map, vec2(5, 0));
            assert_eq!(level.add_tiles(map, vec2(7, 0)).piece().0, 0);
            assert_eq!(level.order.current(), 2);
        })
        .expect_err("the third map exceeds the limit");
    assert_eq!(error.code(), "T0607");
    assert_eq!(game.digest(), before);

    game.step()?;
    let after = game.digest();
    game.rewind(1)?;
    assert_eq!(game.digest(), before);
    assert!(game.replay_next()?);
    assert_eq!(game.digest(), after);
    Ok(())
}

#[test]
fn a_refused_map_leaves_no_partial_or_replacement_placements() {
    use crate::level::{LevelEditLoan, Recipe, Tilemaps};

    #[derive(Default)]
    struct Refused(std::sync::Mutex<Option<Error>>);

    impl crate::space::requests::Refuse for Refused {
        fn refuse(&self, error: Error) {
            self.0.lock().unwrap().get_or_insert(error);
        }
    }

    let mut valid = Tilemap::from_rows(["o"]);
    valid.bind(7);
    let mut unknown = Tilemap::from_rows(["o?"]);
    unknown.bind(9);
    let missing = Tilemap::from_rows(["o"]);
    let tiles = Tileset::new("gate").spawns('o', || ());
    let maps = Tilemaps::from([(7, valid.clone()), (9, unknown.clone())]);
    let prior = Recipe::default();

    for (map, code) in [(&unknown, "T0604"), (&missing, "T0606")] {
        let mut loan = LevelEditLoan::default();
        loan.prepare(0);
        let refused = Refused::default();
        let order = super::PlacementOrder::default();
        let mut edit = loan.view(&prior, tiles.layout(), &maps, 2, &refused, &order);
        let error = || refused.0.lock().unwrap().take().expect("map refused");
        assert_eq!(edit.add_tiles(map, Vec2::ZERO).piece().0, 0);
        assert_eq!(error().code(), code);
        assert_eq!(order.current(), 0);
        assert!(edit.edits.spawns.is_empty());
        assert!(edit.edits.recipe.is_none());

        let first = edit.load(&valid).drawn_with("snow");
        assert_eq!(first.0, 1);
        let earlier = edit.edits.recipe.clone();
        assert_eq!(edit.load(map).drawn_with("ice").0, 0);
        assert_eq!(error().code(), code);
        assert_eq!(order.current(), 1);
        assert_eq!(edit.edits.recipe, earlier);
        assert_eq!(edit.edits.spawns.len(), 1);
        let (piece, placed, index) = edit.edits.spawns[0];
        assert_eq!((piece, placed.glyph, index), (first, 'o', 0));
    }
}
