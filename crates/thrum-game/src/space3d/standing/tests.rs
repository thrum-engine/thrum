use crate::{
    TestGame,
    prelude::*,
    rule::access::{Parameter, Signature},
};

const DOORS: Layer = Layer::new("doors");

#[derive(Debug, Eq, PartialEq)]
struct Work {
    start: usize,
    current: usize,
    walks: usize,
    builds: u64,
}

fn work(space: Space3d<'_>) -> Work {
    let view = space.view;
    Work {
        start: view.rows.motion.start().visits(),
        current: view.rows.current.rows().visits(),
        walks: view.rows.current.rows().rebuilds(),
        builds: view.rows.current.builds(),
    }
}

fn game() -> Result<TestGame> {
    Game::new("Retained layers")
        .max_entities(16)
        .scene(|scene: &mut Scene| {
            scene.rules(|_: Space3d<'_>| {});
        })
        .test()
}

#[derive(Resource, Default)]
struct Stage(u32);

fn inspect(space: Space3d<'_>) {
    assert_eq!(space.within(Vec3::ZERO, 8192).count(), 32);
    assert_eq!(space.at_tick_start().within(Vec3::ZERO, 8192).count(), 32);
}

fn move_one(
    mut stage: ResMut<'_, Stage>,
    mut poses: Query<'_, (Entity, &mut Transform3d), With<Collider3d>>,
) {
    stage.0 += 1;
    if stage.0 == 3 {
        let first = poses.iter().next().expect("a collider").0;
        poses.get_mut(first).expect("first pose").1.position.x += 1;
    }
}

#[test]
fn three_reads_and_a_tick_start_only_visit_the_rows_that_can_move() -> Result {
    let mut signature = Signature::default();
    signature.0.push(Parameter::Space3d);
    assert!(signature.uses_space3d());
    assert!(!signature.needs_entities());
    let mut game = Game::new("Standing")
        .max_entities(1024)
        .resource(Stage::default())
        .scene(|scene: &mut Scene| {
            scene.on_enter(|mut entities: Entities<'_>| {
                for i in 0..1024_i32 {
                    let at = Transform3d::at(i * 4, 0, 0);
                    if i % 32 == 0 {
                        entities.spawn((at, Collider3d::sphere(0.5)));
                    } else {
                        entities.spawn((at,));
                    }
                }
            });
            scene.rules((inspect, move_one, inspect, inspect));
        })
        .test()?;
    for (start, current, builds) in [
        (32, 32, 1),
        (32, 32, 1),
        (32, 33, 2),
        (33, 33, 2),
        (33, 33, 2),
    ] {
        game.step()?;
        assert_eq!(
            game.run(work)?,
            Work {
                start,
                current,
                walks: 1,
                builds
            }
        );
    }
    let digest = game.digest();
    game.rewind(3)?;
    for _ in 0..3 {
        assert!(game.replay_next()?);
    }
    assert_eq!(game.digest(), digest);
    Ok(())
}

#[test]
fn a_moving_parent_carries_its_descendants_and_keeps_other_layers() -> Result {
    let mut game = game()?;
    let parent = game.spawn((Transform3d::at(1, 0, 0),))?;
    let child = game.spawn((Transform3d::ORIGIN, Collider3d::sphere(1).offset(1, 0, 0)))?;
    let tip = game.spawn((Transform3d::ORIGIN, Collider3d::sphere(0.5)))?;
    game.spawn((
        Transform3d::at(12, 0, 0),
        Collider3d::cuboid(1, 2, 1).on(DOORS),
    ))?;
    game.run(move |mut entities: Entities<'_>| {
        entities
            .attach(child)
            .to(parent)
            .keep_local(Transform3d::at(1, 0, 0));
        entities
            .attach(tip)
            .to(child)
            .keep_local(Transform3d::at(4, 0, 0));
    })?;
    game.step()?;
    let before = game.run(work)?;
    game.set(parent, Transform3d::at(3, 0, 0))?;
    let after = game.run(move |space: Space3d<'_>| {
        let now = space.rows().find(tip).expect("tip").centre;
        assert_eq!(now, vec3(8, 0, 0));
        assert_eq!(
            space.at_tick_start().rows().find(tip).expect("tip").centre,
            vec3(6, 0, 0)
        );
        assert_eq!(space.motion_of(child).delta(), vec3(2, 0, 0));
        assert_eq!(space.motion_of(tip).delta(), vec3(2, 0, 0));
        work(space)
    })?;
    assert_eq!(after.walks, before.walks);
    assert_eq!(after.current - before.current, 3);
    assert_eq!(after.builds - before.builds, 1);
    assert_eq!(game.space_layer_builds(DOORS), 1);
    game.run(move |mut entities: Entities<'_>| assert!(entities.disable(parent)))?;
    game.run(|space: Space3d<'_>| assert_eq!(space.nearest(Vec3::ZERO).count(), 1))?;
    game.run(move |mut entities: Entities<'_>| assert!(entities.enable(parent)))?;
    game.run(|space: Space3d<'_>| assert_eq!(space.nearest(Vec3::ZERO).count(), 3))?;
    Ok(())
}

#[test]
fn changing_parts_layers_and_membership_keeps_spawn_order_and_no_retired_slots() -> Result {
    let mut game = game()?;
    let ball = Collider3d::sphere(1);
    let at = Transform3d::ORIGIN;
    let first = game.spawn((at, ball))?;
    let second = game.spawn((at, ball))?;
    game.step()?;
    let before = game.run(work)?;
    game.set(second, ball.offset(1, 0, 0))?;
    let later = game.run(work)?;
    assert_eq!(later.current - before.current, 1);
    assert_eq!(later.walks, before.walks);
    assert_eq!(later.builds - before.builds, 1);
    game.set(
        second,
        Collider3d::compound(&[ball, ball.offset(3, 0, 0)])
            .on(DOORS)
            .sensor(),
    )?;
    game.run(move |space: Space3d<'_>| {
        assert_eq!(
            space
                .within(Vec3::ZERO, 8)
                .on(DOORS)
                .first()
                .expect("sensor")
                .entity,
            second
        );
        let rows = space.rows();
        assert_eq!(rows.parts(rows.find(second).expect("door")).len(), 2);
    })?;
    assert!(game.despawn(first)?);
    // Tie the centres, so the result depends on spawn order after slot reuse.
    let newest = game.spawn((Transform3d::at(1.5, 0, 0), ball))?;
    game.run(move |space: Space3d<'_>| {
        let entities = space
            .within(Vec3::ZERO, 8)
            .iter()
            .map(|near| near.entity)
            .collect::<Vec<_>>();
        assert_eq!(entities, [second, newest]);
        assert!(space.rows().find(first).is_none());
    })?;
    game.run(move |mut entities: Entities<'_>| entities.remove::<Collider3d>(second))?;
    assert!(game.despawn(newest)?);
    game.run(|space: Space3d<'_>| assert!(!space.nearest(Vec3::ZERO).any()))?;
    game.run(move |mut entities: Entities<'_>| entities.insert(second, ball))?;
    game.run(move |space: Space3d<'_>| {
        assert_eq!(
            space.nearest(Vec3::ZERO).first().expect("back").entity,
            second
        );
    })?;
    Ok(())
}

#[test]
fn a_missed_trail_refreshes_only_colliders_and_then_resumes() -> Result {
    let mut game = game()?;
    let body = game.spawn((Transform3d::ORIGIN, Collider3d::sphere(0.5)))?;
    game.spawn((Transform3d::ORIGIN,))?;
    let before = game.run(work)?;
    for x in 1..=1025 {
        game.set(body, Transform3d::at(x, 0, 0))?;
    }
    let after = game.run(move |space: Space3d<'_>| {
        assert_eq!(space.within(vec3(1025, 0, 0), 1).count(), 1);
        assert!(!space.within(Vec3::ZERO, 1).any());
        work(space)
    })?;
    assert_eq!(after.current - before.current, 1);
    assert_eq!(after.walks - before.walks, 1);
    assert_eq!(game.run(work)?, after);
    Ok(())
}

#[test]
fn a_refused_layer_is_retried_and_then_repaired() -> Result {
    let mut game = game()?;
    let body = game.spawn((Transform3d::ORIGIN, Collider3d::sphere(1)))?;
    game.step()?;
    game.set(body, Collider3d::sphere(1).offset(40_000, 0, 0))?;
    let before = game.digest();
    for _ in 0..2 {
        assert_eq!(game.step().expect_err("outside domain").code(), "T0310");
        assert_eq!(game.digest(), before);
    }
    game.set(body, Collider3d::sphere(1).offset(3, 0, 0))?;
    game.step()?;
    game.run(|space: Space3d<'_>| {
        assert_eq!(
            space
                .nearest(Vec3::ZERO)
                .first()
                .expect("restored")
                .position,
            vec3(3, 0, 0)
        );
    })?;
    Ok(())
}

#[test]
fn an_entering_scene_cannot_see_previous_occupants() -> Result {
    let mut game = Game::new("Empty entry")
        .scene(|scene: &mut Scene| {
            scene.on_enter(|space: Space3d<'_>| assert!(!space.nearest(Vec3::ZERO).any()));
            scene.rules(|_: Space3d<'_>| {});
        })
        .test()?;
    game.spawn((Transform3d::ORIGIN, Collider3d::sphere(1)))?;
    game.step()?;
    game.go_to(())?;
    game.run(|space: Space3d<'_>| assert!(!space.nearest(Vec3::ZERO).any()))?;
    Ok(())
}

#[test]
fn matching_rows_in_two_worlds_do_not_share_a_change_point() -> Result {
    let capture = || -> Result<_> {
        let mut game = game()?;
        game.spawn((Transform3d::ORIGIN, Collider3d::sphere(1)))?;
        game.step()?;
        game.run(|space: Space3d<'_>| space.rows().seen().expect("whole world"))
    };
    let first = capture()?;
    let second = capture()?;
    assert_eq!(first.members, second.members);
    assert_eq!(first.tree, second.tree);
    assert_ne!(first.colliders, second.colliders);
    assert_ne!(first.transforms, second.transforms);
    Ok(())
}

#[test]
fn moving_one_sensor_does_not_compare_the_solid_table_or_rescan_sensor_slots() -> Result {
    let mut game = game()?;
    let door = Collider3d::sphere(1).on(DOORS);
    let eye = game.spawn((Transform3d::ORIGIN, door.sensor()))?;
    for x in 1..16 {
        game.spawn((Transform3d::at(x, 0, 0), door))?;
    }
    let costs = |space: Space3d<'_>| {
        let layer = &space.view.rows.current.layers()[&DOORS];
        let (solid, sensors) = layer.comparisons();
        (layer.builds(), solid, sensors)
    };
    assert_eq!(game.run(costs)?, (1, 1, 1));
    game.set(eye, Transform3d::at(-1, 0, 0))?;
    assert_eq!(game.run(costs)?, (2, 1, 1));
    Ok(())
}
