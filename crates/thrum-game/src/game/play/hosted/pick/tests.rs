//! A tool asks for pixels of real pictures, over its link, and is told what the game put there.
#[cfg(target_os = "macos")]
mod metal;

#[cfg(target_os = "macos")]
#[test]
fn a_pixel_names_what_drew_it_in_2d() -> metal::Outcome {
    metal::flat()
}

#[cfg(target_os = "macos")]
#[test]
fn a_pixel_names_what_drew_it_in_3d() -> metal::Outcome {
    metal::solid()
}

#[cfg(target_os = "macos")]
#[test]
fn a_pixel_names_the_tree_of_a_wood() -> metal::Outcome {
    metal::wood()
}

#[cfg(target_os = "macos")]
#[test]
fn a_picture_that_a_save_puts_off_is_answered_with_one_of_the_new_code() -> metal::Outcome {
    metal::saves()
}

#[cfg(target_os = "macos")]
#[test]
fn an_old_pixel_reply_keeps_the_current_lookup() -> metal::Outcome {
    metal::pick_identity()
}

/// The page can be recycled while a lookup is out. A live slot number
/// alone cannot identify the entity or the appearance that used it.
#[test]
fn a_held_pick_keeps_the_old_model_after_slot_reuse() -> crate::Result {
    use super::{Appearance, Slots};
    use crate::{Camera3d, Color, Game, Model, Scene, Transform3d, definition::material::Pattern};
    let mut game = Game::new("One slot")
        .max_entities(1)
        .scene(|scene: &mut Scene| scene.camera(Camera3d::default()))
        .test()?;
    let old = game.spawn((
        Transform3d::at(0, 0, -3),
        Model::sphere(1).material(crate::Material::brick(Color::RED)),
    ))?;
    let selected = game.published_view();
    let slot = selected
        .presentation
        .published()
        .slots()
        .handle(old.stable())
        .expect("first model")
        .slot;
    let held = Slots::capture(selected.page());
    assert!(game.despawn(old)?);
    let next = game.spawn((Transform3d::at(0, 0, -3), Model::cuboid(1, 1, 1)))?;
    game.step_ticks(12)?;
    let now = Slots::capture(game.published_view().page());
    assert_ne!(old, next);
    assert_eq!(now.get(slot).expect("replacement").entity, next);
    assert!(matches!(
        now.model(slot),
        Some(Appearance::Shape("cuboid", _))
    ));
    assert_eq!(held.get(slot).expect("original model").entity, old);
    assert!(matches!(
        held.model(slot),
        Some(Appearance::Shape("sphere", Some(Pattern::Brick)))
    ));
    Ok(())
}
