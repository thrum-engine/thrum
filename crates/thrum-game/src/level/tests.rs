//! Body identities follow the authoritative recipe, including older recipes
//! which use the same compiled geometry.

use std::sync::Arc;

use super::{Built, FixedKey, Level2d};
use crate::prelude::*;

#[derive(Content)]
struct Room(Tilemap);

const WALL: Layer = Layer::new("wall");

#[test]
fn shared_geometry_preserves_a_sheet_change_but_detects_a_replaced_piece() -> Result {
    let mut game = Game::new("Static body identities")
        .scene(|scene: &mut Scene| {
            scene.level_shapes(2);
            scene.tiles(Tileset::new("stone").solid('#', WALL));
        })
        .test_setup()
        .with_content("room", Room(Tilemap::from_rows(["#"])))
        .start()?;
    let mut key = FixedKey::default();
    assert!(key.matches(&game.level2d()));
    let wall = Rect::centered(vec2(5, 0), 1, 1);
    let (floor, first) = game.run(move |rooms: Content<'_, Room>, mut level: LevelMut2d<'_>| {
        let map = level.load(&rooms.get(test_id("room")).0).piece();
        (map, level.add_rect(wall, WALL))
    })?;
    let initial = game.level2d();
    let recipe = Arc::clone(initial.recipe);
    let built = Arc::clone(initial.built);
    let owners = || (Arc::strong_count(&recipe), Arc::strong_count(&built));
    let before = owners();
    assert!(!key.matches(&initial));
    key.remember(&initial);
    assert!(key.matches(&initial));
    assert_eq!(before, owners());

    game.run(move |mut level: LevelMut2d<'_>| assert!(level.redraw(floor, "snow")))?;
    let redrawn = game.level2d();
    assert!(Arc::ptr_eq(&built, redrawn.built));
    assert!(!Arc::ptr_eq(&recipe, redrawn.recipe));
    assert!(key.matches(&redrawn));
    assert!(std::ptr::eq(
        key.recipe.as_ptr(),
        Arc::as_ptr(redrawn.recipe)
    ));

    let replacement = game.run(move |mut level: LevelMut2d<'_>| {
        assert!(level.remove(first));
        level.add_rect(wall, WALL)
    })?;
    let current = game.level2d();
    assert_ne!(replacement, first);
    assert!(Arc::ptr_eq(&built, current.built));
    assert!(!key.matches(&current));
    key.remember(&current);
    let earlier = Level2d::view(&built, &recipe, None, Num::ZERO);
    let ids = |level: Level2d<'_>| level.fixed_shapes().map(|(id, ..)| id).collect::<Vec<_>>();
    assert_eq!(ids(earlier)[0], ids(current)[0]);
    assert_ne!(ids(earlier)[1], ids(current)[1]);
    assert!(!key.matches(&earlier));
    key.remember(&earlier);
    assert!(key.matches(&earlier));
    drop(game);
    drop(recipe);
    drop(built);
    assert!(key.recipe.upgrade().is_none());
    assert!(key.built.upgrade().is_none());
    Ok(())
}

#[test]
fn a_new_build_cannot_reuse_a_cached_body_by_recipe_alone() -> Result {
    let mut game = Game::new("Distinct geometry")
        .scene(|scene: &mut Scene| scene.level_shapes(1))
        .test()?;
    game.run(|mut level: LevelMut2d<'_>| {
        level.add_rect(Rect::centered(vec2(0, 0), 2, 1), WALL);
    })?;
    let level = game.level2d();
    let mut key = FixedKey::default();
    key.remember(&level);
    let built = Arc::new(Built::compile(
        level.recipe,
        &super::layout::TileLayout::default(),
        &super::Tilemaps::default(),
    )?);
    let rebuilt = Level2d::view(&built, level.recipe, None, Num::ZERO);
    assert!(!key.matches(&rebuilt));
    assert!(key.matches(&level));
    Ok(())
}

#[test]
fn two_readers_borrow_the_same_scene_allocation_while_a_writer_stages_its_recipe() -> Result {
    let mut game = Game::new("One current recipe")
        .scene(|scene: &mut Scene| scene.level_shapes(1))
        .test()?;
    game.run(
        |first: Level2d<'_>, second: Level2d<'_>, mut edit: LevelMut2d<'_>| {
            assert!(std::ptr::eq(first.recipe, second.recipe));
            assert!(std::ptr::eq(first.built, second.built));
            assert!(std::ptr::eq(first.recipe.as_ref(), edit.prior));
            edit.add_rect(Rect::centered(vec2(0, 0), 2, 1), WALL);
            assert_eq!(first.piece_count(), 0);
            assert_eq!(second.piece_count(), 0);
        },
    )?;
    assert_eq!(game.level2d().piece_count(), 1);
    Ok(())
}

#[cfg(feature = "multiplayer")]
#[test]
fn drawing_an_upper_row_reads_each_needed_column_once() {
    let set = Tileset::new("rock").draws('猫', "cave/rock");
    let above = "猫".repeat(1024);
    for (row, expected) in [
        ("猫".repeat(1024), 1024),
        (format!("猫{}", "?".repeat(1023)), 1),
        (format!("?猫??猫{}", "?".repeat(1019)), 5),
        ("?".repeat(1024), 0),
    ] {
        let mut visited = 0;
        let chars = above.chars().inspect(|_| visited += 1);
        super::DrawnLayer::visit_row(set.layout(), &row, Some(chars), |_, _, top| {
            assert!(!top);
        });
        assert_eq!(visited, expected);
    }
}

#[cfg(feature = "multiplayer")]
#[test]
fn snow_on_ragged_rows_uses_full_tile_names_and_cell_centres() {
    let set = Tileset::new("rock")
        .tile_size(2)
        .draws('雪', "cave/rock")
        .draws('猫', "cave/rock")
        .draws('🌲', "woods/rock");
    let layer = super::DrawnLayer {
        map: 9,
        origin: vec2(-7, 3),
        sheet: "winter",
    };
    let rows = ["雪?猫🌲", "猫?🌲", "雪??猫", "", "猫"];
    let maps = super::Tilemaps::from([(9, Tilemap::from_rows(rows))]);
    let mut draws = Vec::new();
    layer.visit(set.layout(), &maps, |sheet, tile, at, size, top| {
        assert_eq!((sheet, tile, size), ("winter", "rock", num(2.0)));
        draws.push((at, top));
    });
    assert_eq!(
        draws,
        [
            (vec2(-6, 12), true),
            (vec2(-2, 12), true),
            (vec2(0, 12), true),
            (vec2(-6, 10), false),
            (vec2(-2, 10), true),
            (vec2(-6, 8), false),
            (vec2(0, 8), true),
            (vec2(-6, 4), true),
        ],
    );
}
