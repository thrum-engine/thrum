use super::*;
use crate::{Camera3d, Draw3d, EffectAsset, Game, Light3d, Scene, Spot3d};
use bytemuck::Zeroable;
use thrum_schema::effect::Names;

fn show(mut draw: Draw3d<'_>) {
    const DUST: EffectAsset = EffectAsset::new("effects/dust");
    for far in [2.0, 6.0, 4.0] {
        draw.burst(DUST, [0.0, 0.0, -far])
            .lasting(crate::seconds(9));
    }
    draw.burst(DUST, [0.0, 0.0, 5.0]);
    draw.light(
        Light3d::point(crate::Color::rgb(1.0, 0.0, 0.0), 5),
        [0.0, 0.0, -2.0],
    );
    draw.line([0.0, 0.0, -3.0], Spot3d::from([0.0, 1.0, -3.0]));
}

#[test]
fn a_picture_is_written_from_far_to_near_with_nothing_from_behind_the_eye() {
    let mut game = Game::new("Lab")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0; 3], [0.0, 0.0, -1.0]));
            scene.each_frame(show);
        })
        .test()
        .expect("a game");
    game.session.services_mut().hosted = true;
    game.draw_sample(0.0, None, Some([320.0, 180.0]))
        .expect("a picture");
    let (records, _drawer) = drawn3d::pair(64, DECALS);
    let writer = Writer::new(records, None, 64);
    let catalog = Assets::read("[]", None).expect("no assets");
    writer.write(game.screens.active().primary(), &catalog);
    writer.records.inspect(|quads, batches| {
        let far: Vec<_> = quads.iter().map(|quad| -quad.a[2]).collect();
        assert_eq!(far, [6.0, 4.0, 3.0, 2.0]);
        assert_eq!(quads[2].look, look::RIBBON);
        assert_eq!(batches, 1);
        // The red light stands in the near dust, and lights the far dust less.
        let red = |quad: &Quad| quad.light[0] & 0xffff;
        assert!(red(&quads[3]) > red(&quads[1]));
        assert_eq!(quads[3].light[0] >> 16, 0);
    });
    assert!(game.definition.art().drawn.is_some());
}

#[test]
fn a_tall_picture_is_drawn_while_any_of_it_shows() -> crate::Result<()> {
    const DUST: EffectAsset = EffectAsset::new("dust");
    const TALL: crate::SpriteAsset = crate::SpriteAsset::new("marks/tall");
    // Its middle is over the top of the picture, and its foot is in it.
    const AT: [f32; 3] = [0.0, 3.7, -5.0];
    let mut game = Game::new("Lab")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0; 3], [0.0, 0.0, -1.0]).fov(60.0));
            scene.each_frame(|mut draw: Draw3d<'_>| {
                draw.decal(TALL, AT, [0.0, 0.0, 1.0])
                    .size(0.5)
                    .lasting(crate::seconds(0.001));
                draw.burst(DUST, AT);
            });
        })
        .test()?;
    game.session.services_mut().hosted = true;
    let mut names = Names::default();
    names.add_sheet("marks", &["tall".into()], std::iter::empty());
    let dust = names.load(
        std::path::Path::new("dust.effect.ron"),
        "Effect3d(sprite: Frame(\"marks/tall\"), count: 1, life: 0.001, speed: 0.0, size: [(0.0, 0.5)])",
    ).expect("a dust effect with a tall frame");
    game.install_effects([(DUST.id, dust)].into());
    let sheet = r#"[{"sheet": "marks", "frames": ["tall"], "clips": {"go": {"frames": ["tall"], "fps": 1.0}}, "tiles": {}, "cells": {}}]"#;
    let catalog = Assets::read(sheet, None)?;
    let mut kept = Kept::default();
    game.draw_sample(0.02, None, Some([320.0, 180.0]))?;
    let mut shows = |kept: &Kept| -> crate::Result<[usize; 2]> {
        let shapes = Arc::new(kept.shapes(&catalog));
        game.screens
            .active()
            .primary()
            .with_value::<UsesDraw3d, _>(|uses| {
                uses.expect("Draw3d").shapes.replace(Arc::clone(&shapes));
            });
        game.draw_sample(0.02, None, Some([320.0, 180.0]))?;
        let looks = game.screens.active().primary().looks.borrow();
        let decals = looks.drawn3d.as_ref().expect("drawings").shown_decals.len();
        Ok([
            decals,
            looks.particles.as_ref().expect("particles").settled3d.len(),
        ])
    };
    assert_eq!(shows(&kept)?[0], 0, "a square one would be out of sight");
    let mut frame = SheetFrame::zeroed();
    frame.source_size = [32, 128];
    kept.frames
        .insert((0, "tall".into()), Art { sheet: 0, frame });
    assert_eq!(kept.shapes(&catalog).0.len(), 2, "a frame and a clip");
    assert_eq!(shows(&kept)?, [1, 1]);
    Ok(())
}
