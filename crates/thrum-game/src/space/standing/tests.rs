use crate::{TestGame, prelude::*};

use super::*;

impl Standing {
    /// Hold what was kept from tick to tick against where the family tree says things stand.
    fn assert_fresh(&self, colliders: &Query<'_, (Entity, &Collider2d)>, family: &Family<'_>) {
        let mut count = 0;
        for (entity, collider) in colliders {
            let at = family.world2d(entity);
            let body = self.body(entity).expect("a collider that stands");
            assert_eq!(
                body.centre,
                at.position + at.turn.rotate(collider.offset * at.scale)
            );
            assert_eq!(body.collider.layer, collider.layer);
            assert_eq!(body.collider.geometry, collider.geometry.scaled(at.scale));
            count += 1;
        }
        assert_eq!(self.rows.iter().flatten().count(), count);
        assert_eq!(self.slots.len(), count);
        let mut circles = 0;
        for (&layer, rows) in &self.layers {
            let mut others = 0;
            rows.grid.each(|circle| {
                let body = self.at(circle.slot).expect("a grid's body");
                assert_eq!(body.collider.layer, layer);
                assert_eq!(body.circle(circle.slot).centre, circle.centre);
                assert_eq!(body.circle(circle.slot).radius, circle.radius);
                others += usize::from(!round(body));
                circles += 1;
            });
            assert_eq!(rows.others, others);
        }
        assert_eq!(circles, count);
    }
}

const LAYERS: [Layer; 3] = [Layer::new("a"), Layer::new("b"), Layer::new("c")];

#[derive(Component)]
struct Mover;

fn collider(random: &mut Random) -> Collider2d {
    let size = random.between(0.1, 1.5);
    let shape = match random.below(4) {
        0 => Collider2d::rect(size, 1),
        1 => Collider2d::capsule(size / 2, size + 1),
        // Larger than a cell of the grid.
        2 => Collider2d::circle(size * 3),
        _ => Collider2d::circle(size),
    };
    shape.on(*random.pick(&LAYERS).expect("a layer"))
}

fn place(random: &mut Random) -> Vec2 {
    vec2(random.between(-20, 20), random.between(-20, 20))
}

fn standing(at: Vec2) -> Transform2d {
    Transform2d::at(at.x, at.y)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "SDK rule parameters are passed by value"
)]
fn come_and_go(
    mut entities: Entities<'_>,
    movers: Query<'_, Entity, (With<Mover>, WithDisabled)>,
    mut random: Random,
) {
    let movers: Vec<_> = movers.iter().collect();
    for _ in 0..random.below(4) {
        let mover = entities.spawn((Mover, standing(place(&mut random)), collider(&mut random)));
        if !movers.is_empty() && random.below(3) == 0 {
            entities
                .attach(mover)
                .to(*random.pick(&movers).expect("a mover"))
                .keep_local(Transform2d::at(1, 0));
        }
    }
    for _ in 0..random.below(3) {
        if movers.is_empty() {
            return;
        }
        let mover = *random.pick(&movers).expect("a mover");
        match random.below(6) {
            0..3 => {
                entities.despawn(mover);
            }
            3 => {
                entities.disable(mover);
            }
            4 => {
                entities.enable(mover);
            }
            _ => entities.remove::<Collider2d>(mover),
        }
    }
}

fn wander(
    mut movers: Query<'_, (&mut Transform2d, Option<&mut Collider2d>), With<Mover>>,
    mut random: Random,
) {
    for (at, body) in &mut movers {
        match random.below(12) {
            0 => at.teleport(place(&mut random)),
            1..4 => {
                at.position += vec2(random.between(-2, 2), random.between(-2, 2));
            }
            4 => at.scale = random.between(0.5, 2),
            5 => {
                if let Some(body) = body {
                    *body = collider(&mut random);
                }
            }
            _ => {}
        }
    }
}

/// Hold every query against one that looks at every collider.
#[expect(
    clippy::needless_pass_by_value,
    reason = "SDK rule parameters are passed by value"
)]
fn ask(
    space: Space2d<'_>,
    colliders: Query<'_, (Entity, &Collider2d)>,
    family: Family<'_>,
    mut random: Random,
) {
    space.standing().assert_fresh(&colliders, &family);
    for space in [space, space.at_tick_start()] {
        let standing = space.standing();
        let bodies: Vec<Body> = standing.rows.iter().flatten().copied().collect();
        for _ in 0..4 {
            let at = place(&mut random);
            let layer = *random.pick(&LAYERS).expect("a layer");
            let distance = |body: &Body| (body.centre - at).length_squared();
            let nearest = bodies
                .iter()
                .filter(|body| body.collider.layer == layer)
                .min_by(|a, b| {
                    let order = distance(a).partial_cmp(&distance(b)).expect("finite");
                    order.then(a.entity.cmp(&b.entity))
                })
                .map(|body| body.entity);
            let found = space.nearest(at).on(layer).first().map(|near| near.entity);
            assert_eq!(found, nearest);
            assert_eq!(
                space
                    .nearest(at)
                    .on(layer)
                    .iter()
                    .next()
                    .map(|near| near.entity),
                nearest
            );
            let radius = random.between(0, 6);
            let mut within: Vec<_> = space
                .within(at, radius)
                .iter()
                .map(|near| near.entity)
                .collect();
            within.sort_unstable();
            let circle = Collider2d::circle(radius).shape(at);
            let mut touching: Vec<_> = bodies
                .iter()
                .filter(|body| circle.intersects_shape(body.collider.shape(body.centre)))
                .map(|body| body.entity)
                .collect();
            touching.sort_unstable();
            assert_eq!(within, touching);
            space
                .sweep_circle(at, place(&mut random), radius / 4)
                .assert_meets_all();
        }
        for body in bodies.iter().take(12) {
            space.motion_of(body.entity).sweep().assert_meets_all();
        }
    }
}

fn wild() -> TestGame {
    Game::new("Wild")
        .max_entities(512)
        .scene(|scene: &mut Scene| {
            scene.space2d(Space2d::cells(2));
            scene.rules((ask, come_and_go, wander, ask, wander));
        })
        .test()
        .expect("the wild game")
}

#[test]
fn colliders_kept_from_tick_to_tick_answer_as_new_ones_do() {
    let mut game = wild();
    game.step_ticks(80).expect("every query holds");
    // Ticks taken back and taken again.
    let later = game.digest();
    game.rewind(20).expect("kept ticks");
    game.step_ticks(20).expect("every query holds");
    assert_eq!(game.digest(), later);
}

#[test]
fn replacing_a_borrowed_grid_keeps_the_unchanged_colliders() -> Result {
    fn snapshot(space: Space2d<'_>) -> Arc<Standing> {
        Arc::clone(&space.view.rows.current)
    }

    let mut game = Game::new("Snapshots")
        .scene(|scene: &mut Scene| scene.rules(|_: Space2d<'_>| {}))
        .test()?;
    let first = game.spawn((Transform2d::ORIGIN, Collider2d::circle(1)))?;
    let second = game.spawn((Transform2d::at(5, 6), Collider2d::circle(1)))?;
    let before = game.run(snapshot)?;
    assert!(Arc::ptr_eq(&before, &game.run(snapshot)?));
    game.set(first, Transform2d::at(2, 3))?;
    let after = game.run(snapshot)?;
    assert!(!Arc::ptr_eq(&before, &after));
    assert_eq!(before.body(first).expect("old place").centre, Vec2::ZERO);
    assert_eq!(after.body(first).expect("new place").centre, vec2(2, 3));
    assert_eq!(after.body(second).expect("unchanged").centre, vec2(5, 6));
    Ok(())
}

#[test]
fn an_entering_scene_sees_its_own_colliders_without_listing_the_old_world() -> Result {
    use crate::rule::access::{Parameter, Signature};

    fn empty(space: Space2d<'_>) {
        assert!(!space.nearest(Vec2::ZERO).any());
    }

    fn enter(mut entities: Entities<'_>) {
        entities.spawn((Transform2d::at(5, 6), Collider2d::circle(1)));
    }

    fn arrived(space: Space2d<'_>) {
        assert_eq!(space.nearest(Vec2::ZERO).count(), 1);
        assert_eq!(
            space
                .nearest(Vec2::ZERO)
                .first()
                .expect("new arrival")
                .position,
            vec2(5, 6)
        );
    }

    let mut signature = Signature::default();
    signature.0.push(Parameter::Space);
    assert!(signature.reads_space());
    assert!(!signature.needs_entities());
    signature.0.push(Parameter::Family);
    assert!(signature.needs_entities());

    let mut game = Game::new("Scene membership")
        .scene(|scene: &mut Scene| {
            scene.on_enter((empty, enter, arrived));
            scene.rules(|_: Space2d<'_>| {});
        })
        .test()?;
    game.spawn((Transform2d::ORIGIN, Collider2d::circle(1)))?;
    game.step()?;
    game.go_to(())?;
    game.run(arrived)?;
    Ok(())
}

#[test]
fn reverting_a_birth_restores_a_grid_without_the_born_collider() -> Result {
    let mut game = Game::new("Reverted birth")
        .max_entities(1025)
        .scene(|scene: &mut Scene| {
            scene.rules((
                |_: Space2d<'_>| {},
                |mut births: Entities<'_>| {
                    births.spawn((Transform2d::at(-9, 0), Collider2d::circle(1)));
                },
            ));
        })
        .test()?;
    game.run(|mut entities: Entities<'_>| {
        for x in 0..1024 {
            if x % 32 == 0 {
                entities.spawn((Transform2d::at(x, 0), Collider2d::circle(1)));
            } else {
                entities.spawn((Transform2d::at(x, 0),));
            }
        }
    })?;
    game.step()?;
    game.rewind(1)?;
    let count = game.run(|space: Space2d<'_>| space.nearest(Vec2::ZERO).count())?;
    assert_eq!(count, 32);
    Ok(())
}
