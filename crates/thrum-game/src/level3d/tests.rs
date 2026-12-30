//! A rule reads the held level for its entire invocation. Its edits become
//! visible to the following rule and to navigation only at the barrier.

use crate::prelude::*;

#[derive(Params)]
struct Building<'t> {
    first: Level3d<'t>,
    second: Level3d<'t>,
    edit: LevelMut3d<'t>,
}

#[test]
fn the_readers_and_editor_share_one_current_recipe_until_the_barrier() -> Result {
    const WALL: Layer = Layer::new("wall");
    assert_eq!(
        size_of::<<Level3d<'static> as crate::rule::params::Param>::State>(),
        0
    );
    let mut game = Game::new("One 3D recipe")
        .scene(|scene: &mut Scene| {
            scene.level_shapes(2);
            scene.on_enter(|mut level: LevelMut3d<'_>| {
                level.add_box(Vec3::ZERO, vec3(1, 1, 1), WALL);
            });
            scene.rules((
                |mut levels: Building<'_>| {
                    assert!(std::ptr::eq(levels.first.recipe, levels.second.recipe));
                    assert!(std::ptr::eq(levels.first.built, levels.second.built));
                    assert!(std::ptr::eq(levels.first.recipe, levels.edit.prior));
                    levels.edit.add_box(vec3(2, 0, 0), vec3(1, 1, 1), WALL);
                    assert_eq!(levels.first.piece_count(), 1);
                    assert_eq!(levels.second.piece_count(), 1);
                },
                |level: Level3d<'_>| assert_eq!(level.piece_count(), 2),
            ));
        })
        .test()?;

    let before = game.digest();
    game.step()?;
    let after = game.digest();
    let error = game
        .run(|mut level: LevelMut3d<'_>| {
            level.add_box(vec3(4, 0, 0), vec3(1, 1, 1), WALL);
        })
        .expect_err("the third box exceeds the limit");
    assert_eq!(error.code(), "T0607");
    assert_eq!(game.digest(), after);
    game.rewind(1)?;
    assert_eq!(game.digest(), before);
    assert!(game.replay_next()?);
    assert_eq!(game.digest(), after);
    Ok(())
}
