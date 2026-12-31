use super::*;

fn stands(game: &mut TestGame, entity: Entity) -> Transform2d {
    game.run(move |family: Family<'_>| family.world2d(entity))
        .expect("a place")
}

fn attached(game: &mut TestGame, child: Entity, parent: Entity, local: Transform2d) {
    game.run(move |mut entities: Entities<'_>| {
        entities.attach(child).to(parent).keep_local(local);
    })
    .expect("attached");
}

#[derive(Component)]
struct Arm;

fn swing(mut arms: Query<'_, &mut Transform2d, With<Arm>>) {
    for at in &mut arms {
        at.position.x += num(0.05);
    }
}

// (11) A body attached to another entity is stepped where it stands in the world, and its
// transform stays relative to its parent. A shield carried by an arm shoves the crate in its
// way, one born on a far arm sweeps nothing on its way there, and a rock hung on a turned and
// scaled arm falls straight down in the world.
#[test]
fn an_attached_body_is_stepped_where_it_stands() {
    let mut game = start(|scene| {
        scene.physics2d(Physics2d::gravity(Vec2::ZERO));
        scene.rules((swing, physics::step));
    });
    let arm = game.spawn((Transform2d::at(20, 0), Arm)).expect("an arm");
    let left_alone = game.spawn(ball(10, 0)).expect("a ball on the way");
    let pushed = game.spawn(ball(24, 0)).expect("a ball ahead");
    let shield = game
        .spawn((
            Transform2d::ORIGIN,
            Body2d::kinematic(),
            Collider2d::rect(1, 1),
        ))
        .expect("a shield");
    attached(&mut game, shield, arm, Transform2d::at(2, 0));
    steps(&mut game, 60);
    assert_eq!(at(&game, shield), Transform2d::at(2, 0));
    assert!(near(stands(&mut game, shield).position.x, num(25.0), 0.01));
    assert_eq!(at(&game, left_alone), Transform2d::at(10, 0));
    let ahead = at(&game, pushed).position.x;
    assert!(ahead > num(25.9), "{ahead:?}");

    let mut game = start(|scene| scene.rules(physics::step));
    let arm = game
        .spawn((Transform2d::at(5, 10).turned(Angle::degrees(90)).scaled(2),))
        .expect("an arm");
    let rock = game.spawn(ball(0, 0)).expect("a rock");
    attached(&mut game, rock, arm, Transform2d::at(1, 0));
    let free = game.spawn(ball(-5, 12)).expect("a free rock");
    steps(&mut game, 60);
    let (hung, fell) = (stands(&mut game, rock), at(&game, free));
    assert!(near(hung.position.x, num(5.0), 0.001), "{hung:?}");
    assert!(
        near(hung.position.y, fell.position.y, 0.001),
        "{hung:?} {fell:?}"
    );
    assert!(fell.position.y < num(8.0));
}

// (12) A body on a body goes where the step puts it, not there and its parent's way as well,
// and an attached body still falls asleep.
#[test]
fn a_body_on_a_moving_body_is_carried_once() {
    let mut game = start(|scene| {
        scene.on_enter(|mut entities: Entities<'_>| {
            entities.spawn(floor());
        });
        scene.rules(physics::step);
    });
    let below = game.spawn(ball(0, 3)).expect("a carrier");
    let above = game.spawn(ball(0, 0)).expect("a rider");
    attached(&mut game, above, below, Transform2d::at(3, 0));
    let free = game.spawn(ball(6, 3)).expect("a free ball");
    steps(&mut game, 20);
    let (rides, falls) = (stands(&mut game, above), at(&game, free));
    assert!(falls.position.y < num(2.9));
    assert!(
        near(rides.position.y, falls.position.y, 0.001),
        "{rides:?} {falls:?}"
    );
    steps(&mut game, 240);
    let rests = stands(&mut game, above);
    assert!(near(rests.position.y, num(0.5), 0.02), "{rests:?}");
    // It stays asleep, even once what it is on drives away by its own velocity.
    for tick in 0..120 {
        assert!(body(&game, above).asleep(), "awake at {tick}");
        if tick == 60 {
            game.run(move |mut bodies: Query<'_, &mut Body2d>| {
                let below = bodies.get_mut(below).expect("the carrier");
                below.set_velocity(vec2(-3, 0));
            })
            .expect("a push");
        }
        steps(&mut game, 1);
    }
    let left = stands(&mut game, above);
    assert!(near(left.position.x, rests.position.x, 0.001), "{left:?}");
    assert!(at(&game, below).position.x < num(-0.5));
}

/// Sails and turns from the second tick.
fn sail(mut arms: Query<'_, &mut Transform2d, With<Arm>>, tick: Tick) {
    let sails = tick.number() > tick_no(1);
    for at in arms.iter_mut().filter(|_| sails) {
        at.position.x += num(0.05);
        at.turn += Angle::degrees(3);
    }
}

// (13) A kinematic body on something that moves goes by its own velocity and spin as well, at the
// rate it does on something still: while a rule carries it and while the step does. A rule's write
// to it is where it ends the tick, and it goes on from there.
#[test]
fn a_kinematic_child_goes_by_its_own_velocity_on_what_carries_it() {
    let mut game = start(|scene| {
        scene.physics2d(Physics2d::gravity(Vec2::ZERO));
        scene.rules((sail, physics::step));
    });
    let flying = |y: i32, body: Body2d| {
        let body = body.moving(vec2(3, 1)).spinning(0.5);
        (Transform2d::at(0, y), body, Collider2d::circle(0.5))
    };
    let mounted = Transform2d::at(2, 1);
    let ships = [
        game.spawn((Transform2d::ORIGIN,)),
        game.spawn((Transform2d::at(0, 40), Arm)),
        game.spawn(flying(80, Body2d::kinematic())),
        game.spawn(flying(120, Body2d::dynamic())),
    ];
    let lifts = ships.map(|ship| {
        let lift = Body2d::kinematic().moving(vec2(0.5, 1)).spinning(1);
        let lift = game.spawn((mounted, lift, Collider2d::rect(1, 0.2)));
        let lift = lift.expect("a lift");
        attached(&mut game, lift, ship.expect("a ship"), mounted);
        lift
    });
    // One with no velocity keeps its very transform.
    let braced = Transform2d::at(1, -1).turned(Angle::degrees(37));
    let brace = game.spawn((braced, Body2d::kinematic(), Collider2d::rect(1, 0.2)));
    let brace = brace.expect("a brace");
    let ship = game.find::<With<Arm>>();
    attached(&mut game, brace, ship[0], braced);
    steps(&mut game, 40);
    assert_eq!(at(&game, brace), braced);
    let still = at(&game, lifts[0]);
    let gone = still.position - mounted.position;
    let expected = vec2(num(0.5), 1) * num(40.0 / 60.0);
    assert!(gone.distance(expected) < num(0.001), "{gone:?}");
    assert!(near(still.turn.direction().x, num(-0.5), 0.001));
    for lift in lifts {
        let on = at(&game, lift);
        let apart = on.position.distance(still.position);
        assert!(apart < num(0.0005), "{on:?} {still:?}");
        let turned = on.turn.direction().distance(still.turn.direction());
        assert!(turned < num(0.0005), "{on:?} {still:?}");
    }

    let put = Transform2d::at(-1, 2);
    game.set(lifts[1], put).expect("a write");
    steps(&mut game, 1);
    assert_eq!(at(&game, lifts[1]), put);
    steps(&mut game, 1);
    let gone = at(&game, lifts[1]).position - put.position;
    assert!(near(gone.length(), num(1.118 / 60.0), 0.001), "{gone:?}");
}

/// A hatch, which shrinks by a step a tick to an exact zero or by a share of what is left.
#[derive(Component)]
struct Hatch {
    exact: bool,
}

fn open_and_close(mut hatches: Query<'_, (&mut Transform2d, &Hatch)>, tick: Tick) {
    let step = num(1.0 / 30.0);
    for (at, hatch) in &mut hatches {
        at.scale = if tick.number() > tick_no(150) {
            (at.scale + step).min(1)
        } else if hatch.exact {
            (at.scale - step).max(0)
        } else {
            at.scale * num(0.7)
        };
    }
}

/// Pushes the blocks hard upward for as long as they are gone.
fn heave(mut blocks: Query<'_, &mut Body2d, With<Probe>>, tick: Tick) {
    if (tick_no(60)..tick_no(140)).contains(&tick.number()) {
        for body in &mut blocks {
            body.push(vec2(0, 5000));
        }
    }
}

// (14) A body is as large to the step as it looks. One whose parent shrinks to nothing leaves the
// world, so what stood on it falls and no push is saved up for it, and it is back as that grows.
#[test]
fn a_body_goes_and_comes_back_with_the_size_of_its_parent() {
    let mut game = start(|scene| {
        scene.on_enter(|mut entities: Entities<'_>| {
            let floor = Collider2d::rect(200, 1);
            entities.spawn((Transform2d::at(0, -0.5), Body2d::fixed(), floor));
        });
        scene.rules((open_and_close, heave, physics::step));
    });
    let mount = Transform2d::at(0, 0.5);
    let crate_at = |x: i32| {
        let body = Body2d::dynamic();
        (Transform2d::at(x, 1.5), body, Collider2d::rect(1, 1))
    };
    let mut columns = Vec::new();
    for (column, kind) in (0..).zip([
        Body2d::kinematic(),
        Body2d::fixed(),
        Body2d::dynamic(),
        Body2d::dynamic().upright(),
    ]) {
        for exact in [false, true] {
            let x = 8 * column + 4 * i32::from(exact);
            let hatch = game.spawn((Transform2d::at(x, 0), Hatch { exact }));
            let block = game.spawn((mount, kind, Collider2d::rect(1, 1), Probe));
            let block = block.expect("a block");
            attached(&mut game, block, hatch.expect("a hatch"), mount);
            columns.push((block, game.spawn(crate_at(x)).expect("a crate")));
        }
    }
    steps(&mut game, 145);
    for &(_, above) in &columns {
        let fell = at(&game, above).position.y;
        assert!(near(fell, num(0.5), 0.02), "{fell:?}");
    }
    steps(&mut game, 120);
    for (block, above) in columns {
        let (stood, lifted) = (stands(&mut game, block), at(&game, above));
        assert_eq!(stood.scale, Num::ONE);
        // Two crates that are pushed apart may end side by side, but neither was flung.
        assert!(stood.position.y < num(1.6), "{stood:?}");
        assert!(stood.position.distance(lifted.position) > num(0.9));
    }
}

// (15) A body takes the scale of its entity: one twice as large rests twice as high and has four
// times the mass, and it is resized while it lies.
#[test]
fn a_body_is_as_large_as_its_entity() {
    let mut game = start(|scene| {
        scene.on_enter(|mut entities: Entities<'_>| {
            entities.spawn(floor());
        });
        scene.rules(physics::step);
    });
    let crate_of = |x: i32, scale: i32| {
        let at = Transform2d::at(x, 2).scaled(scale);
        (at, Body2d::dynamic(), Collider2d::rect(1, 1))
    };
    let small = game.spawn(crate_of(-3, 1)).expect("a crate");
    let large = game.spawn(crate_of(3, 2)).expect("a large crate");
    let mass = |game: &TestGame, crate_: Entity| body(game, crate_).mass_now();
    assert_eq!(mass(&game, large), mass(&game, small) * 4);
    steps(&mut game, 90);
    let high = |game: &TestGame, crate_: Entity| at(game, crate_).position.y;
    assert!(near(high(&game, small), num(0.5), 0.02));
    assert!(near(high(&game, large), num(1.0), 0.02));
    let grown = at(&game, small).scaled(2);
    game.set(small, grown).expect("a write");
    steps(&mut game, 90);
    let stands = high(&game, small);
    assert!(near(stands, num(1.0), 0.02), "{stands:?}");
}

#[test]
fn a_stationary_kinematic_floor_wakes_sleepers_when_its_support_changes() {
    for edit in 0..3 {
        let mut game = start_marked(|scene| {
            scene.on_enter(|mut entities: Entities<'_>| {
                entities.spawn((
                    Transform2d::at(0, -0.5),
                    Body2d::kinematic(),
                    Collider2d::rect(8, 1),
                    Support,
                ));
                entities.spawn((
                    Transform2d::at(2, 0.5),
                    Body2d::dynamic(),
                    Collider2d::rect(1, 1),
                    Upper,
                ));
            });
            scene.rules(physics::step);
        });
        steps(&mut game, 120);
        let floor = game.single::<With<Support>>().unwrap();
        let top = game.single::<With<Upper>>().unwrap();
        assert!(body(&game, top).asleep());
        if edit == 0 {
            game.run(move |mut entities: Entities<'_>| {
                entities.insert(floor, Collider2d::rect(1, 1));
            })
            .unwrap();
        } else {
            game.run(move |mut poses: Query<'_, &mut Transform2d>| {
                let pose = poses.get_mut(floor).unwrap();
                if edit == 1 {
                    pose.scale = num(0.1);
                } else {
                    pose.teleport(vec2(20, -0.5));
                }
            })
            .unwrap();
        }
        steps(&mut game, 30);
        assert!(
            !body(&game, top).asleep() && at(&game, top).position.y < num(0.0),
            "edit {edit}, y={:?}, asleep={}",
            at(&game, top).position.y,
            body(&game, top).asleep()
        );
    }
}

/// A floor can change parent or store a different local size and still offer the very
/// same support. Only taking it away in the final rule should disturb the sleeper.
#[test]
fn sleep_depends_on_the_final_support_in_world_space() -> Result {
    fn change(
        tick: Tick,
        roots: Query<'_, Entity, With<Other>>,
        mut floors: Query<'_, (Entity, &mut Collider2d, &mut Transform2d), With<Support>>,
        mut entities: Entities<'_>,
    ) {
        let root = roots.iter().next().unwrap();
        let (floor, shape, at) = floors.iter_mut().next().unwrap();
        if tick.number() == tick_no(127) {
            entities.attach(floor).to(root).keep_world();
        } else if tick.number() == tick_no(128) {
            entities.detach(floor).keep_world();
        } else if tick.number() == tick_no(129) {
            entities.insert(floor, *shape);
        } else if tick.number() == tick_no(130) {
            *shape = Collider2d::rect(16, 2);
            at.scale = num(0.5);
        } else if tick.number() == tick_no(131) {
            entities.attach(floor).to(root).keep_local(at.pose());
        }
    }

    for kind in [Body2d::fixed(), Body2d::kinematic()] {
        let mut game = start_marked(|scene| scene.rules((change, physics::step)));
        game.spawn((Transform2d::at(12, 0), Other))?;
        game.spawn((
            Transform2d::at(0, -0.5),
            kind,
            Collider2d::rect(8, 1),
            Support,
        ))?;
        let top = game.spawn((
            Transform2d::at(2, 0.5),
            Body2d::dynamic(),
            Collider2d::rect(1, 1),
        ))?;
        game.step_ticks(126)?;
        assert!(body(&game, top).asleep());
        let mut seen = Vec::new();
        for tick in 127..=142 {
            game.step()?;
            assert_eq!(body(&game, top).asleep(), tick < 131, "tick {tick}");
            seen.push(game.digest());
        }
        assert!(at(&game, top).position.y < 0.4);
        game.rewind(seen.len())?;
        for digest in seen {
            game.step()?;
            assert_eq!(game.digest(), digest);
        }
    }
    Ok(())
}

#[test]
fn resizing_several_posts_wakes_only_the_islands_they_reach() {
    let mut game = start_marked(|scene| {
        scene.on_enter(|mut level: LevelMut2d<'_>, mut entities: Entities<'_>| {
            level.add_rect(Rect::new(vec2(-10, -1), vec2(30, 0)), Layer::new("ground"));
            for x in [8, -2] {
                entities.spawn((
                    Transform2d::at(x, 0.5),
                    Body2d::fixed(),
                    Collider2d::rect(1, 1),
                    Support,
                ));
            }
            for x in [0, 10, 20] {
                entities.spawn((
                    Transform2d::at(x, 0.5),
                    Body2d::dynamic(),
                    Collider2d::rect(1, 1),
                    Upper,
                ));
            }
        });
        scene.rules(physics::step);
    });
    let sleeping = |game: &mut TestGame| {
        game.run(|q: Query<'_, &Body2d, With<Upper>>| {
            q.iter().map(Body2d::asleep).collect::<Vec<_>>()
        })
        .unwrap()
    };
    steps(&mut game, 120);
    assert_eq!(sleeping(&mut game), [true, true, true]);
    game.run(|mut q: Query<'_, &mut Collider2d, With<Support>>| {
        for post in &mut q {
            *post = Collider2d::rect(3.6, 1);
        }
    })
    .unwrap();
    game.step().unwrap();
    assert_eq!(sleeping(&mut game), [false, false, true]);
    steps(&mut game, 180);
    assert_eq!(sleeping(&mut game), [true, true, true]);
}
