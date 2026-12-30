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
        size_of::<<Level3d<'static> as crate::execution::params::Param>::State>(),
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

#[derive(Default)]
struct Refused(std::sync::Mutex<Option<Error>>);

impl crate::space::requests::Refuse for Refused {
    fn refuse(&self, error: Error) {
        self.0.lock().unwrap().get_or_insert(error);
    }
}

impl Refused {
    fn code(&self) -> Option<&'static str> {
        self.0.lock().unwrap().take().as_ref().map(Error::code)
    }
}

const WALL: Layer = Layer::new("stone");

#[test]
fn a_file_keeps_its_pieces_while_code_reuses_slots_and_never_handles() {
    use super::{
        Held, Level3dEditLoan, Piece, Recipe, Solid,
        asset::{FromFile, Known},
    };
    use crate::{ids::location::Origin, space::material::Feel};
    use std::sync::Arc;
    let known = Arc::new(Known {
        level: LevelAsset::new("village"),
        print: 13,
        marks: Vec::new(),
        objects: Vec::new(),
    });
    let piece = |id, solid, from| Piece {
        id: LevelPiece(id),
        solid,
        made: Origin::default(),
        feel: Feel::default(),
        from,
    };
    let wall = Solid::Box(Vec3::ZERO, vec3(1, 1, 1), WALL);
    let linked = FromFile {
        object: 4,
        print: 9,
    };
    let mark = Mark::new("start");
    let held = Held {
        recipe: Arc::new(Recipe {
            next: 3,
            pieces: vec![
                piece(1, Solid::File(Arc::clone(&known)), None),
                piece(2, wall.clone(), Some(linked)),
                piece(3, wall, None),
            ],
            marks: vec![(mark, Vec3::ZERO)],
        }),
        ..Held::default()
    };
    let mut slot = Level3dEditLoan::default();
    let errors = Refused::default();
    let mut edit = slot.view(&held, 1, false, &errors);
    edit.set_mark(mark, Vec3::ZERO);
    assert!(!edit.remove(LevelPiece(100)));
    assert_eq!(edit.add_box(Vec3::ZERO, vec3(1, 1, 1), WALL), LevelPiece(0));
    assert_eq!(errors.code(), Some("T0607"));
    assert!(edit.edits.recipe.is_none());
    edit.clear();
    assert_eq!(edit.current().pieces, held.recipe.pieces[..2]);
    assert_eq!(edit.current().marks, []);
    assert_eq!(edit.add_box(Vec3::ZERO, vec3(1, 1, 1), WALL), LevelPiece(4));
    assert!(edit.remove(LevelPiece(2)));
    assert_eq!(edit.add_box(Vec3::ZERO, vec3(1, 1, 1), WALL), LevelPiece(0));
    assert_eq!(errors.code(), Some("T0607"));
    assert!(edit.remove(LevelPiece(4)));
    assert_eq!(edit.add_box(Vec3::ZERO, vec3(1, 1, 1), WALL), LevelPiece(5));
    assert_eq!(edit.load(&Terrain::flat(8), WALL), LevelPiece(6));
    assert_eq!(edit.current().pieces.len(), 2);
    assert!(
        matches!(&edit.current().pieces[0].solid, Solid::File(file) if Arc::ptr_eq(file,&known))
    );
    assert_eq!(held.recipe.next, 3);
}

#[test]
fn the_last_handle_can_be_reloaded_but_never_reissued() {
    use super::{
        Held, Level3dEditLoan, Recipe,
        file::{
            Plan,
            bring::{FileEdits, bring_in},
        },
    };
    use crate::ids::location::Made;
    struct Empty;
    impl FileEdits for Empty {
        fn retire(&mut self, _: Entity) {
            unreachable!()
        }
        fn move_to(&mut self, _: Entity, _: Transform3d) {
            unreachable!()
        }
        fn arrive(&mut self, _: impl Spawn) {
            unreachable!()
        }
    }
    let held = Held {
        recipe: std::sync::Arc::new(Recipe {
            next: u64::MAX - 1,
            ..Recipe::default()
        }),
        ..Held::default()
    };
    let file = |name| Plan::new(LevelAsset::new(name), WALL.into(), Made::here());
    let mut slot = Level3dEditLoan::default();
    let errors = Refused::default();
    let mut edit = slot.view(&held, 4, false, &errors);
    for _ in 0..2 {
        bring_in(&file("hall"), &mut edit, &mut Empty, []);
        assert_eq!(errors.code(), None);
        assert_eq!(edit.current().pieces.len(), 1);
        assert_eq!(edit.current().pieces[0].id, LevelPiece(u64::MAX));
    }
    edit.set_mark(Mark::new("keep"), Vec3::ZERO);
    let previous = edit.current().clone();
    bring_in(&file("street"), &mut edit, &mut Empty, []);
    assert_eq!(errors.code(), Some("T0401"));
    assert_eq!(edit.current(), &previous);
    assert_eq!(edit.load(&Terrain::flat(8), WALL), LevelPiece(0));
    assert_eq!(errors.code(), Some("T0401"));
    assert_eq!(edit.current(), &previous);
}

#[test]
fn clearing_and_replacing_a_full_recipe_replays_from_the_prior_generation() -> Result {
    let mut game = Game::new("Replace 3D terrain")
        .scene(|scene: &mut Scene| {
            scene.level_shapes(1_024);
            scene.on_enter(|mut level: LevelMut3d<'_>| {
                for i in 0..1_024 {
                    let piece = level.add_box(vec3(i % 32, 0, i / 32), vec3(1, 1, 1), WALL);
                    assert_eq!(piece.0, u64::try_from(i).unwrap() + 1);
                }
            });
            scene.rules(|mut level: LevelMut3d<'_>| {
                let replaced = level.load(&Terrain::flat(16), WALL);
                assert_eq!(replaced.0, 1_025);
                assert!(level.remove(replaced));
                assert_eq!(level.add_box(Vec3::ZERO, vec3(1, 1, 1), WALL).0, 1_026);
            });
        })
        .test()?;
    assert_eq!(game.level3d().piece_count(), 1_024);
    let held = game.digest();
    game.step()?;
    let changed = game.digest();
    assert_eq!(game.level3d().piece_count(), 1);
    game.rewind(1)?;
    assert_eq!(game.digest(), held);
    assert!(game.replay_next()?);
    assert_eq!(game.digest(), changed);
    Ok(())
}
