use std::sync::{Arc, atomic::Ordering::Relaxed};

use crate::{
    Hit3d, TestGame,
    prelude::*,
    space::trajectory::{Path, Traced, Waypoint},
    space3d::Space3dLoan,
};

const TARGETS: Layer = Layer::new("targets");

fn game() -> Result<TestGame> {
    Game::new("Swept paths")
        .max_entities(1024)
        .scene(|scene: &mut Scene| scene.rules(|_: Space3d<'_>| {}))
        .test()
}

fn separate(space: Space3d<'_>) -> Space3dLoan {
    let source = space.view;
    Space3dLoan {
        current: Arc::clone(&source.current),
        motion: Arc::clone(&source.motion),
        paths: Arc::clone(&source.paths),
        tick_dt: source.tick_dt,
        level: source.level.clone(),
        requests: source.requests.clone(),
        sweeps: super::Sweeps::default(),
    }
}

/// A fresh view's first sweep walks every other body. Compare every
/// returned field against the warmed view, for both query forms.
fn compare(space: Space3d<'_>, subject: Entity) -> Vec<Hit3d> {
    let view = separate(space);
    let direct = Space3d {
        view: &view,
        at_start: space.at_start,
    };
    let expected = direct.motion_of(subject).sweep().hits().collect::<Vec<_>>();
    let sweep = space.motion_of(subject).sweep();
    assert_eq!(sweep.hits().collect::<Vec<_>>(), expected);
    assert_eq!(sweep.first_hit(), expected.first().copied());
    expected
}

#[test]
fn one_off_and_sparse_sweeps_pay_for_the_index_only_once() -> Result {
    let mut game = game()?;
    game.run(|mut entities: Entities<'_>| {
        for x in 0..1000 {
            entities.spawn((Transform3d::at(8 * x, 0, 0), Collider3d::sphere(0.5)));
        }
    })?;
    game.step()?;
    game.run(|mut poses: Query<'_, &mut Transform3d>| {
        for pose in &mut poses {
            pose.position.z += 1;
        }
    })?;
    game.run(|space: Space3d<'_>| {
        let mut observed = separate(space);
        observed.sweeps.current.work = Some(Box::default());
        let space = Space3d {
            view: &observed,
            at_start: space.at_start,
        };
        let view = &space.view.sweeps.current;
        for (index, body) in space.rows().bodies.iter().enumerate() {
            assert_eq!(space.motion_of(body.entity).delta(), vec3(0, 0, 1));
            assert_eq!(space.motion_of(body.entity).sweep().first_hit(), None);
            if index == 0 {
                assert!(view.index.get().is_none());
            }
        }
        let work = view.work.as_ref().unwrap();
        assert_eq!(work.indexed.load(Relaxed), 1000);
        // First cast walks all bodies. Each later cast sees only itself.
        assert_eq!(work.offered.load(Relaxed), 1999);
        assert!(work.boxes.load(Relaxed) < 22_000);
        assert_eq!(work.pairs.load(Relaxed), 999);
        assert!(space.view.sweeps.start.index.get().is_none());
    })?;
    Ok(())
}

#[test]
fn all_coincident_shapes_are_hit_in_spawn_order() -> Result {
    let mut game = game()?;
    game.run(|mut entities: Entities<'_>| {
        for _ in 0..64 {
            entities.spawn((Transform3d::ORIGIN, Collider3d::sphere(0.5)));
        }
    })?;
    game.step()?;
    game.run(|space: Space3d<'_>| {
        let mut observed = separate(space);
        observed.sweeps.current.work = Some(Box::default());
        let space = Space3d {
            view: &observed,
            at_start: space.at_start,
        };
        let ids = space
            .rows()
            .bodies
            .iter()
            .map(|body| body.entity)
            .collect::<Vec<_>>();
        for &subject in &ids {
            let hits = space
                .motion_of(subject)
                .sweep()
                .hits()
                .map(|hit| hit.entity)
                .collect::<Vec<_>>();
            assert!(
                hits.into_iter()
                    .eq(ids.iter().copied().filter(|&id| id != subject).map(Some))
            );
        }
        let work = space.view.sweeps.current.work.as_ref().unwrap();
        assert_eq!(work.indexed.load(Relaxed), 64);
        assert_eq!(work.offered.load(Relaxed), 4096);
    })?;
    Ok(())
}

fn out_and_back(from: Vec3, bend: Vec3) -> Traced<Vec3> {
    let mut path = Path::straight(from, from);
    path.bends.push(Waypoint {
        position: bend,
        time: Num::ONE / 2,
    });
    Traced {
        path,
        pose: from,
        cut: false,
    }
}

#[test]
fn moving_targets_offsets_bends_cuts_and_tolerance_match_every_body() -> Result {
    let mut game = game()?;
    let ball = Collider3d::sphere(0.5);
    let subject = game.spawn((Transform3d::ORIGIN, ball))?;
    let from = vec3(10, 0, -4);
    let body = ball.offset(0, 0, 4).on(TARGETS);
    let left = game.spawn((Transform3d::from(from), body))?;
    let right = game.spawn((Transform3d::from(from), body.sensor()))?;
    let jump = game.spawn((Transform3d::at(-10, 0, 0), ball.on(TARGETS)))?;
    let gap = Num::ONE / thrum_sim3d::CONTACT_TOLERANCE_DENOMINATOR;
    let close = game.spawn((Transform3d::at(0, Num::ONE + gap, 0), ball))?;
    let pair = Collider3d::compound(&[ball.offset(-10, 0, 0), ball.offset(10, 0, 0)]);
    let offset = game.spawn((Transform3d::at(10, 0, 0), pair))?;
    for x in 30..45 {
        game.spawn((Transform3d::at(x, 0, 0), ball))?;
    }
    game.step()?;
    game.set(jump, Transform3d::at(10, 0, 0))?;
    game.run(move |space: Space3d<'_>| {
        let mut view = separate(space);
        let paths = Arc::make_mut(&mut view.paths);
        for id in [left, right] {
            paths.insert(id, out_and_back(from, vec3(0, 0, -4)));
        }
        let end = vec3(10, 0, 0);
        paths.insert(
            jump,
            Traced {
                path: Path::straight(end, end),
                pose: end,
                cut: true,
            },
        );
        let current = Space3d {
            view: &view,
            at_start: false,
        };
        let _ = current.motion_of(subject).sweep().first_hit();
        let hits = compare(current, subject);
        let met = |entity| hits.iter().any(|hit| hit.entity == Some(entity));
        assert!(met(left) && met(right) && met(close) && met(offset));
        assert!(!met(jump));
        let targets = current.motion_of(subject).sweep().on(TARGETS);
        assert!(
            targets
                .hits()
                .map(|hit| hit.entity)
                .eq([Some(left), Some(right)])
        );
        assert_eq!(
            targets.except(left).first_hit().and_then(|hit| hit.entity),
            Some(right)
        );
        let initial = current.at_tick_start();
        let _ = initial.motion_of(subject).sweep().first_hit();
        assert_eq!(
            initial.motion_of(subject).sweep().on(TARGETS).first_hit(),
            None
        );
        for body in &current.rows().bodies {
            compare(current, body.entity);
            compare(initial, body.entity);
        }
        assert!(
            view.sweeps.current.index.get().is_some() && view.sweeps.start.index.get().is_some()
        );
    })?;
    Ok(())
}

#[test]
fn the_index_keeps_domain_refusals_even_for_a_distant_target() -> Result {
    let mut game = game()?;
    let ball = Collider3d::sphere(0.25);
    let mover = game.spawn((Transform3d::ORIGIN, ball))?;
    let target = game.spawn((Transform3d::at(10, 0, 0), ball))?;
    for x in 20..36 {
        game.spawn((Transform3d::at(x, 0, 0), ball))?;
    }
    game.step()?;
    let digest = game.digest();
    for warm in [false, true] {
        let error = game
            .run(move |space: Space3d<'_>| {
                let mut view = separate(space);
                Arc::make_mut(&mut view.paths)
                    .insert(target, out_and_back(vec3(10, 0, 0), vec3(40_000, 0, 0)));
                let current = Space3d {
                    view: &view,
                    at_start: false,
                };
                if warm {
                    assert!(
                        current
                            .motion_of(mover)
                            .sweep()
                            .except(target)
                            .first_hit()
                            .is_none()
                    );
                }
                let _ = current.motion_of(mover).sweep().first_hit();
            })
            .expect_err("outside domain");
        assert_eq!(error.code(), "T0310");
        assert_eq!(game.digest(), digest);
    }
    Ok(())
}

#[derive(Component)]
struct Flyer(bool);

fn cross(mut figures: Query<'_, (&mut Transform3d, &Flyer)>) {
    for (pose, cut) in &mut figures {
        let end = pose.position + vec3(20, 0, 0);
        if cut.0 {
            pose.teleport(end);
        } else {
            pose.position = end;
        }
    }
}

#[test]
fn an_authored_cut_is_not_swept_on_play_or_replay() -> Result {
    let mut game = Game::new("Cuts")
        .scene(|scene: &mut Scene| {
            scene.on_enter(|mut entities: Entities<'_>| {
                let ball = Collider3d::sphere(0.5);
                for (cut, z) in [(false, 0), (true, 12)] {
                    entities.spawn((Transform3d::at(-10, 0, z), ball, Flyer(cut)));
                    entities.spawn((Transform3d::at(0, 0, z), ball));
                }
                for x in 20..36 {
                    entities.spawn((Transform3d::at(x, 0, 0), ball));
                }
            });
            scene.rules((
                cross,
                |space: Space3d<'_>, figures: Query<'_, (Entity, &Flyer)>| {
                    for (id, cut) in &figures {
                        assert_eq!(compare(space, id).len(), usize::from(!cut.0));
                    }
                },
            ));
        })
        .test()?;
    game.step()?;
    let digest = game.digest();
    game.rewind(1)?;
    assert!(game.replay_next()?);
    assert_eq!(game.digest(), digest);
    Ok(())
}

#[test]
fn concurrent_queries_share_the_prepared_boxes() -> Result {
    let mut game = game()?;
    game.run(|mut entities: Entities<'_>| {
        for x in 0..64 {
            entities.spawn((Transform3d::at(4 * x, 0, 0), Collider3d::sphere(0.5)));
        }
    })?;
    game.step()?;
    game.run(|space: Space3d<'_>| {
        let mut observed = separate(space);
        observed.sweeps.current.work = Some(Box::default());
        let space = Space3d {
            view: &observed,
            at_start: space.at_start,
        };
        let cast = || {
            for body in &space.rows().bodies {
                assert!(space.motion_of(body.entity).sweep().first_hit().is_none());
            }
        };
        std::thread::scope(|scope| {
            scope.spawn(cast);
            cast();
        });
        let work = space.view.sweeps.current.work.as_ref().unwrap();
        assert_eq!(work.indexed.load(Relaxed), 64);
        assert_eq!(work.offered.load(Relaxed), 64 + 127);
    })?;
    Ok(())
}
