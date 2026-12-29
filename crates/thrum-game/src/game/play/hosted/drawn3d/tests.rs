use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU32, Ordering},
};

use super::*;
use crate::{Camera3d, Draw3d, EffectAsset, Game, Light3d, Scene, Screen, Spot3d, TestGame};
use bytemuck::Zeroable;

#[cfg(target_os = "macos")]
mod metal;

#[cfg(target_os = "macos")]
#[test]
fn what_is_drawn_lies_on_a_wall_and_hides_behind_it() -> metal::Outcome {
    metal::wall_and_things()
}

#[cfg(target_os = "macos")]
#[test]
fn a_mark_in_the_floors_own_colour_vanishes_in_a_lamplit_room() -> metal::Outcome {
    metal::room_and_marks()
}

#[cfg(target_os = "macos")]
#[test]
fn a_carried_lamp_lights_the_room_and_no_other_and_burns_nothing_white() -> metal::Outcome {
    metal::carried::rooms()
}

#[test]
fn a_half_float_is_within_a_thousandth() {
    let read = |bits: u32| {
        let (exponent, part) = (bits >> 10, bits & 0x3ff);
        f32::from(u16::try_from(1024 + part).unwrap())
            * 2.0_f32.powi(i32::try_from(exponent).unwrap() - 25)
    };
    for value in [1e-3, 0.1, 0.5, 0.999_9, 1.0, 3.7, 1234.0, 65_504.0] {
        let got = read(half(value));
        assert!((got / value - 1.0).abs() < 1e-3, "{value} became {got}");
    }
    assert_eq!([half(0.0), half(-3.0), half(1e-9)], [0; 3]);
    assert_eq!(half(1e9), half(65_504.0));
}

#[test]
fn pieces_of_a_line_share_their_edge_and_keep_their_width_round_a_bend() {
    let joint = |at| Joint {
        at,
        up: None,
        fade: 1.0,
    };
    let joints = [[0.0; 3], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]].map(joint);
    let edges = edges(&joints, Vec3::new(1.0, 0.0, 50.0));
    let [End { side, wider }, next] = [edges[0][1], edges[1][0]];
    assert_eq!((side, wider), (next.side, next.wider), "one edge");
    // Halfway round a right angle, a line is wider by the root of two.
    assert!((wider - 2.0_f32.sqrt()).abs() < 1e-3, "{wider}");
    assert!(
        side.dot(Vec3::new(1.0, -1.0, 0.0).normalize()).abs() > 0.999,
        "{side}"
    );
    assert!(side.dot(edges[0][0].side) > 0.0 && side.dot(edges[1][1].side) > 0.0);
}

#[test]
fn a_flat_trail_that_turns_back_ends_square_on_the_ground_it_lies_on() {
    let up = Vec3::new(0.0, 1.0, 0.1).normalize();
    // There and back along the same slight bend, by a last step of a hair, on ground that leans.
    let there = [[-1.0, 0.1], [-0.3, 0.05], [0.4, -0.02], [0.4002, -0.0201]];
    let back = [[0.35, -0.012], [-0.4, 0.055], [-1.0, 0.09]];
    let joints = there.iter().chain(&back).map(|&[x, z]| Joint {
        at: [x, -z * up.z / up.y, z],
        up: Some(up.to_array()),
        fade: 1.0,
    });
    let joints: Vec<_> = joints.collect();
    let width = 0.8;
    for (piece, ends) in joints.windows(2).zip(edges(&joints, Vec3::Y)) {
        let run = Vec3::from_array(piece[1].at) - Vec3::from_array(piece[0].at);
        for End { side, wider } in ends {
            let across = side.cross(run.normalize());
            assert!(
                (across.length() * width * wider - width).abs() < 1e-3,
                "{run} has {side}, {wider}"
            );
            assert!(
                across.normalize().dot(up).abs() > 0.9999,
                "{side} leaves the ground"
            );
        }
    }
    let turn = edges(&joints, Vec3::Y);
    let [there, back] = [turn[3][0], turn[3][1]];
    assert!(
        there.wider < 1.001 && back.wider < 1.1,
        "{there:?}, {back:?}"
    );
}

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

/// The effects of one file of this text, named `dust`.
fn saved(text: &str) -> crate::Result<BTreeMap<u128, crate::frame::particle::EffectSpec>> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("thrum-saved-effect-{}-{next}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(folder.join("marks")).expect("a folder");
    std::fs::write(
        folder.join("marks/marks.sheet.ron"),
        r#"Sheet(grid: (32, 128), frames: ["tall"])"#,
    )
    .expect("the frame used by the effect");
    std::fs::write(folder.join("dust.effect.ron"), text).expect("a file");
    let read = crate::frame::particle::load_effects_from_dir(&folder);
    std::fs::remove_dir_all(&folder).expect("the folder goes");
    read
}

#[test]
fn a_tall_picture_is_drawn_while_any_of_it_shows() -> crate::Result<()> {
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
                draw.burst(EffectAsset::new("dust"), AT);
            });
        })
        .test()?;
    game.session.services_mut().hosted = true;
    game.install_effects(saved(
        "Effect3d(sprite: Frame(\"marks/tall\"), count: 1, life: 0.001, speed: 0.0, size: [(0.0, 0.5)])",
    )?);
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

#[test]
fn a_saved_effect_file_changes_the_particles_that_already_fly() -> crate::Result<()> {
    let save = |size: f32| {
        saved(&format!(
            "Effect3d(look: Puff, count: 3, life: (9.0, 9.0), speed: (0.0, 0.0), size: [(0.0, {size:?})])"
        ))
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
