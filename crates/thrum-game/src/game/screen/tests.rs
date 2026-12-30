use crate::{Camera3d, Draw3d, EffectAsset, Game, Scene, Screen, TestGame};
use thrum_test_support::Scratch;

#[test]
fn a_saved_effect_file_changes_the_particles_that_already_fly() -> crate::Result<()> {
    let folder = Scratch::new("saved-effect");
    let save = |size: f32| {
        let text = format!(
            "Effect3d(look: Puff, count: 3, life: (9.0, 9.0), speed: (0.0, 0.0), size: [(0.0, {size:?})])"
        );
        std::fs::write(folder.path().join("dust.effect.ron"), text).expect("save dust");
        crate::frame::particle::load_effects_from_dir(folder.path())
    };
    let mut game = Game::new("Lab")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0; 3], [0.0, 0.0, -1.0]));
            scene.each_frame(|mut draw: Draw3d<'_>, mut thrown: Screen<'_, bool>| {
                if !std::mem::replace(&mut *thrown, true) {
                    draw.burst(EffectAsset::new("dust"), [0.0, 0.0, -4.0]);
                }
            });
        })
        .test()?;
    game.install_effects(save(0.5)?);
    let sizes = |game: &mut TestGame| {
        game.screen().advance(crate::seconds(0.1))?;
        let drawn = game.screen().particles3d();
        Ok::<_, crate::Error>(drawn.iter().map(|one| one.size).collect::<Vec<_>>())
    };
    assert_eq!(sizes(&mut game)?, [0.5; 3]);
    game.install_effects(save(0.125)?);
    assert_eq!(sizes(&mut game)?, [0.125; 3]);
    Ok(())
}
