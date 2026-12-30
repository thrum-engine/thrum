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
fn the_declared_argument_alone_links_a_device_writer() -> crate::Result {
    use crate::{Camera3d, Draw3d, Game, Scene};
    let empty = Game::new("No draw")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0; 3], [0.0, 0.0, -1.0]));
        })
        .test()?;
    assert!(empty.definition.art().drawn.is_none());
    let active = Game::new("Draw")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0; 3], [0.0, 0.0, -1.0]));
            scene.each_frame(|_: Draw3d<'_>| {});
        })
        .test()?;
    let initializer = active.definition.art().drawn.expect("draw argument");
    let (writer, _) = super::prepare(initializer, None, 4).expect("a device writer");
    assert_eq!(writer.thrown(), 1.0);
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_declared_writer_submits_a_picture_during_a_rules_trip() -> crate::Result {
    use crate::{
        Camera3d, Draw3d, Game, Scene, Spot3d, frame::draw3d::writer::UsesDraw3d,
        game::assets::Assets,
    };
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    let mut game = Game::new("Draw while away")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0; 3], [0.0, 0.0, -1.0]));
            scene.each_frame(|mut draw: Draw3d<'_>| {
                draw.line([0.0, 0.0, -3.0], Spot3d::from([0.0, 1.0, -3.0]));
            });
        })
        .test()?;
    game.session.services_mut().hosted = true;
    let initializer = game.definition.art().drawn.expect("draw argument");
    let (writer, _drawer) = super::prepare(initializer, None, 4).expect("a device writer");
    let mut rules = super::super::rules::RulesWorker::open().unwrap();
    rules.send(&mut game)?;
    game.draw_sample(0.0, Some(1.0), Some([320.0, 180.0]))?;
    let screen = game.screens.active().primary();
    assert_eq!(
        screen
            .looks
            .borrow()
            .drawn3d
            .as_ref()
            .expect("a line")
            .joints
            .len(),
        2
    );
    let shapes = || {
        screen.with_value::<UsesDraw3d, _>(|draw| {
            Arc::clone(&draw.expect("screen value").shapes.borrow())
        })
    };
    let initial = shapes();
    writer.write(screen, &Assets::default());
    assert!(
        !Arc::ptr_eq(&initial, &shapes()),
        "the writer published its sprite shapes"
    );
    assert!(rules.busy() && game.session.local().is_none());
    assert_eq!(game.published_view().tick(), 0);
    let start = Instant::now();
    while rules.poll(&mut game)?.is_none() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::yield_now();
    }
    assert_eq!(game.published_view().tick(), 1);
    Ok(())
}
