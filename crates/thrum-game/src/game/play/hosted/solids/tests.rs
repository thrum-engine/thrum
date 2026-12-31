use super::super::pieces::FAR_DOME;
use super::*;
use crate::TestGame;

/// No pictures, for shapes that show none.
fn nothing() -> Shown {
    Shown::new(None, None)
}

fn pose(at: Transform3d) -> Pose3d {
    Pose3d::sample(at, None, 1.0, false, false)
}

/// The lowest and highest points of the pieces of an upright model.
fn span(model: &Model) -> [f32; 2] {
    parts(model, pose(Transform3d::at(0, 2, 0)), [1.0; 3]).fold(
        [f32::MAX, f32::MIN],
        |[low, high], part| {
            let (y, up) = (part.position[1], part.basis[1][1]);
            // A dome is the half of its unit that its upright axis points at.
            let ends = if part.pool == Mesh::Dome as u32 || part.pool == FAR_DOME {
                [0.0, up / 2.0]
            } else {
                [-up / 2.0, up / 2.0]
            };
            ends.iter().fold([low, high], |[low, high], end| {
                [low.min(y + end), high.max(y + end)]
            })
        },
    )
}

#[test]
fn a_model_is_as_tall_as_it_says_about_its_centre_or_on_its_foot() {
    for model in [
        Model::cuboid(1, 3, 1),
        Model::cylinder(0.5, 3),
        Model::cone(0.5, 3),
        Model::capsule(0.5, 3),
        Model::sphere(1.5),
    ] {
        let near = |got: [f32; 2], want: [f32; 2]| {
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5),
                "{model:?}: {got:?}"
            );
        };
        near(span(&model), [0.5, 3.5]);
        near(span(&model.clone().standing()), [2.0, 5.0]);
    }
    // Every piece of a capsule is as deep as its size says.
    let flat = Model::capsule(0.5, 3).size(1, 3, 0.2);
    for part in parts(&flat, pose(Transform3d::ORIGIN), [1.0; 3]) {
        assert!((part.basis[2][2].abs() - 0.2).abs() < 1e-5, "{part:?}");
    }
    // Shorter than its own ends, a capsule is a ball.
    assert!((span(&Model::capsule(1, 0.5))[1] - 3.0).abs() < 1e-5);
    assert_eq!(
        parts(&Model::cuboid(1, 0, 1), pose(Transform3d::ORIGIN), [1.0; 3]).count(),
        0
    );
}

/// The player is the first of hundreds who move. More of them than are followed go in the grass
/// farther off, and as many fly over it.
#[test]
fn grass_parts_round_whoever_is_nearest_however_many_move() -> crate::Result {
    use crate::prelude::*;

    #[derive(Component)]
    struct Goes;

    fn go(mut all: Query<'_, &mut Transform3d, With<Goes>>, tick: Tick) {
        for at in &mut all {
            at.position.z -= tick.dt() * 3;
        }
    }

    let field = |scene: &mut Scene| {
        scene.ground(Terrain::shaped(256, 1, |_, _| Num::ZERO).material(SoilAsset::GRASS));
        scene.camera(Camera3d::looking_at([0.0, 2.0, 9.0], [0.0, 1.0, 0.0]));
        scene.rules(go);
    };
    let mut game = Game::new("Drove").component::<Goes>().scene(field).test()?;
    let man = Model::capsule(0.35, 1.8).standing();
    game.spawn((Transform3d::ORIGIN, man.clone(), Goes))?;
    for number in 0..90 {
        let at = |up: i32, z: i32| Transform3d::at(number - 45, up, z);
        game.spawn((at(0, -40), Model::cuboid(1, 1, 2).standing(), Goes))?;
        game.spawn((at(6, 0), Model::cuboid(1, 1, 1), Goes))?;
    }
    // Somebody who waits, and has not moved since the scene began.
    game.spawn((Transform3d::at(2, 0, 4), man))?;
    let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
    let lands = Lands::of(game.render_setup(), None);
    let solids = Solids::of(
        game.render_setup(),
        capacity,
        Reconstruction::Off,
        1 << 27,
        (lands, nothing()),
    );
    let rows = (capacity * POOLS + 1) as usize;
    let mut rows = RenderExtractor::new(rows, rows);
    let mut parted = Vec::new();
    for _ in 0..90 {
        game.step()?;
        solids.extract(
            &mut rows,
            &game.session.world().latest().unwrap(),
            game.published_view(),
        );
        game.screen().picture(true)?;
        let mut retained = solids.retained.borrow_mut();
        let source = retained.source.unwrap();
        let lands = retained.lands.as_mut().unwrap();
        parted = lands.parted(game.published_view(), source, 1.0);
    }
    // Four metres and a half of the player's own way, back to where the grass has risen again.
    let own = parted.iter().filter(|walker| walker.to[0].abs() < 0.1);
    let back = own.clone().map(|walker| walker.from[1]);
    let (first, last) = back.fold((f32::MIN, f32::MAX), |(first, last), z| {
        (first.max(z), last.min(z))
    });
    assert!(own.count() >= 7 && first - last > 3.5, "{first} to {last}");
    assert!(parted.iter().all(|walker| walker.height < 1.0));
    let waits =
        |walker: &thrum_land_gpu::Walker| (walker.to[0] - 2.0).hypot(walker.to[1] - 4.0) < 0.01;
    assert!(parted.iter().any(waits));
    assert!(parted.len() > 40, "{} of the drove", parted.len());
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn the_asset_pass_binds_columns_once_and_skips_an_absent_car_column() -> crate::Result {
    use super::super::props;
    use crate::{
        game::assets::{CatalogModel, Models},
        prelude::*,
    };
    const CART: ModelAsset = ModelAsset::new("cart", [0.0, 1.0, 0.0], [2.0, 2.0, 4.0]);
    let models = Models::from(vec![CatalogModel::new(
        "cart".into(),
        [0.0, 1.0, 0.0],
        [2.0, 2.0, 4.0],
        Vec::new(),
    )]);
    let props = props::Props::new(&models, Some(crate::game::adapters::MODELS)).unwrap();
    let mut work = Vec::new();
    for count in [2, 1024] {
        let mut game = Game::new("Carts")
            .max_entities(1024)
            .scene(|scene: &mut Scene| {
                scene.camera(Camera3d::default());
            })
            .test()?;
        for i in 0..count {
            game.spawn((Transform3d::at(i, 0, 0), Model::new(CART)))?;
        }
        game.step()?;
        let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
        let solids = Solids::of(
            game.render_setup(),
            capacity,
            Reconstruction::Off,
            1 << 27,
            (None, nothing()),
        );
        let view = game.published_view();
        let page = view.page();
        let source = SourceTick {
            epoch: page.id().epoch.0,
            tick: page.id().tick,
            timeline: page.timeline(),
        };
        let before = page.columns_resolved();
        let shown = props.show((&models, None), &solids.cuts(), view, source, 1.0);
        assert_eq!(shown.into_iter().collect::<Vec<_>>(), [0]);
        work.push(page.columns_resolved() - before);
        let cars = page.bind::<Stored<Car>>();
        assert_eq!(cars.visit(|_, _, _| panic!("the scene has no cars")), 0);
    }
    println!("asset and wheel column resolutions for 2 and 1024 models {work:?}");
    assert_eq!(work[0], work[1]);
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn only_a_current_meadow_needs_the_standing_models_again() -> crate::Result {
    use crate::prelude::*;

    fn field(soil: Option<SoilAsset>) -> Result<TestGame> {
        Game::new("Ground")
            .scene(move |scene: &mut Scene| {
                if let Some(soil) = soil {
                    scene.ground(Terrain::shaped(64, 1, |_, _| Num::ZERO).material(soil));
                }
                scene.camera(Camera3d::default());
            })
            .test()
    }

    // Any scene can have prepared the shared terrain host.
    let meadow = field(Some(SoilAsset::GRASS))?;
    for soil in [None, Some(SoilAsset::SAND), Some(SoilAsset::GRASS)] {
        let mut game = field(soil)?;
        for i in 0..64 {
            game.spawn((Transform3d::at(i, 0, 0), Model::cuboid(1, 1, 1)))?;
        }
        let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
        let lands = Lands::of(meadow.render_setup(), None).unwrap();
        let solids = Solids::of(
            game.render_setup(),
            capacity,
            Reconstruction::Off,
            1 << 27,
            (Some(lands), nothing()),
        );
        let rows = (capacity * POOLS + 1) as usize;
        let mut into = RenderExtractor::new(rows, rows);
        for _ in 0..3 {
            game.step()?;
            solids.extract(
                &mut into,
                &game.session.world().latest().unwrap(),
                game.published_view(),
            );
        }
        let before = solids.retained.borrow().complete_walks;
        game.step()?;
        solids.extract(
            &mut into,
            &game.session.world().latest().unwrap(),
            game.published_view(),
        );
        assert_eq!(
            solids.retained.borrow().complete_walks - before,
            usize::from(soil == Some(SoilAsset::GRASS)),
            "{soil:?}"
        );
    }
    Ok(())
}

#[test]
fn changing_just_the_moving_rows_gives_the_same_picture_as_visiting_every_model() -> crate::Result {
    use crate::prelude::*;

    #[derive(Component)]
    struct Moving;

    fn change(
        mut moving: Query<'_, (Entity, &mut Transform3d, &mut Model), With<Moving>>,
        mut entities: Entities<'_>,
        tick: Tick,
    ) {
        let now = |at| tick.number() == Tick::test(at).number();
        for (entity, pose, model) in &mut moving {
            if now(2) || now(3) {
                pose.position.x += num(1.0);
                pose.turn_y(Angle::degrees(15));
            }
            if now(5) {
                *model = Model::capsule(0.5, 3.0);
            }
            if now(6) {
                *model = Model::sphere(0.5);
            }
            if now(8) {
                entities.despawn(entity);
            }
        }
        if now(9) {
            entities.spawn((Transform3d::at(0, 3, 0), Model::cuboid(1, 1, 1)));
        }
    }

    let mut game = Game::new("Rows")
        .component::<Moving>()
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::default());
            scene.rules(change);
        })
        .test()?;
    game.spawn((Transform3d::ORIGIN, Model::cuboid(1, 1, 1), Moving))?;
    for i in 1..=30 {
        game.spawn((Transform3d::at(i, 0, 3), Model::cuboid(1, 2, 1)))?;
    }
    let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
    let solids = || {
        Solids::of(
            game.render_setup(),
            capacity,
            Reconstruction::Off,
            1 << 27,
            (None, nothing()),
        )
    };
    let (sparse, full) = (solids(), solids());
    let rows = (capacity * POOLS + 1) as usize;
    let (mut a, mut b) = (
        RenderExtractor::new(rows, rows),
        RenderExtractor::new(rows, rows),
    );
    let mut reordered = false;
    for ticks in [1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 1] {
        game.step_ticks(ticks)?;
        let page = game.session.world().latest().unwrap();
        // Ask the other extractor for its complete walk, preserving the previous frame.
        full.retained.borrow_mut().tree_stamp = game
            .session
            .world()
            .state()
            .hierarchy
            .tree
            .stamp()
            .wrapping_add(1);
        assert_eq!(
            sparse.extract(&mut a, &page, game.published_view()),
            full.extract(&mut b, &page, game.published_view())
        );
        let (left, right) = (a.frame(), b.frame());
        // A patch retires a piece in place, so its physical order can differ from a fresh walk.
        reordered |= left.slots() != right.slots();
        assert_eq!(left.len(), right.len());
        for (i, &slot) in left.slots().iter().enumerate() {
            let j = right.slots().iter().position(|&s| s == slot).unwrap();
            assert_eq!(left.ids()[i], right.ids()[j]);
            assert_eq!(
                left.generation_at_slot(slot as usize),
                right.generation_at_slot(slot as usize)
            );
            assert_eq!(left.current()[i], right.current()[j]);
            assert_eq!(left.previous()[i], right.previous()[j]);
            assert_eq!(left.basis()[i], right.basis()[j]);
            assert_eq!(left.previous_basis()[i], right.previous_basis()[j]);
            assert_eq!(left.history_valid()[i], right.history_valid()[j]);
            assert_eq!(left.meshes()[i], right.meshes()[j]);
            assert_eq!(left.visuals()[i], right.visuals()[j]);
        }
    }
    assert!(
        reordered,
        "exercise removal and insertion in the retained rows"
    );
    Ok(())
}

/// The row of an attached model stands where the rules have it, and jumps with its parent.
#[test]
fn a_part_has_its_row_on_its_parent() -> crate::Result {
    use crate::prelude::*;

    #[derive(Component)]
    struct Hull;

    #[derive(Resource, Default)]
    struct Go(bool);

    fn jump(mut hulls: Query<'_, &mut Transform3d, With<Hull>>, mut go: ResMut<'_, Go>) {
        for hull in &mut hulls {
            if std::mem::take(&mut go.0) {
                hull.teleport(vec3(90, 0, 0));
            }
        }
    }

    let mut game = Game::new("Yard")
        .component::<Hull>()
        .resource(Go::default())
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::default());
            scene.rules(jump);
        })
        .test()?;
    let hull = game.spawn((Transform3d::at(10, 0, 0), Model::cuboid(2, 1, 4), Hull))?;
    let turret = game.spawn((Transform3d::ORIGIN, Model::cuboid(1, 1, 1)))?;
    game.run(move |mut entities: Entities<'_>| {
        let mount = Transform3d::at(0, 1, 0);
        entities.attach(turret).to(hull).keep_local(mount);
    })?;
    let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
    let solids = Solids::of(
        game.render_setup(),
        capacity,
        Reconstruction::Off,
        1 << 27,
        (None, nothing()),
    );
    let rows = (capacity * POOLS + 1) as usize;
    let mut rows = RenderExtractor::new(rows, rows);
    let mut row = |game: &TestGame| {
        solids.extract(
            &mut rows,
            &game.session.world().latest().unwrap(),
            game.published_view(),
        );
        let frame = rows.frame();
        let row = frame.ids().iter().position(|id| *id == turret.0).unwrap();
        let life = frame.generation_at_slot(frame.slots()[row] as usize);
        (frame.current()[row], frame.previous()[row], life)
    };
    game.step()?;
    let (at, _, life) = row(&game);
    assert_eq!(at, [10.0, 1.0, 0.0]);
    game.step()?;
    assert_eq!(row(&game), ([10.0, 1.0, 0.0], [10.0, 1.0, 0.0], life));
    game.run(|mut go: ResMut<'_, Go>| go.0 = true)?;
    // It jumps in a tick that no picture shows alone.
    game.step_ticks(2)?;
    let (at, from, new) = row(&game);
    assert_eq!((at, from), ([90.0, 1.0, 0.0], [90.0, 1.0, 0.0]));
    assert_ne!(new, life, "the renderer sees no motion over a jump");
    Ok(())
}

/// Rows blend from the tick before to the last one, however many ticks a picture skipped.
#[test]
fn a_row_comes_from_the_tick_before_the_last_one() -> crate::Result {
    use crate::prelude::*;

    #[derive(Component)]
    struct Runner;

    fn run(mut runners: Query<'_, &mut Transform3d, With<Runner>>) {
        for at in &mut runners {
            at.position.x += num(1.0);
            at.rotation = at.rotation * Rot3::about_y(Angle::degrees(90));
        }
    }

    let mut game = Game::new("Track")
        .component::<Runner>()
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::default());
            scene.rules(run);
        })
        .test()?;
    let cube = || Model::cuboid(1, 1, 1);
    let runner = game.spawn((Transform3d::ORIGIN, cube(), Runner))?;
    let flag = game.run(move |mut entities: Entities<'_>| {
        let flag = entities.spawn((Transform3d::ORIGIN, cube()));
        let ahead = Transform3d::at(0, 0, -2);
        entities.attach(flag).to(runner).keep_local(ahead);
        flag
    })?;
    let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
    let solids = Solids::of(
        game.render_setup(),
        capacity,
        Reconstruction::Off,
        1 << 27,
        (None, nothing()),
    );
    let rows = (capacity * POOLS + 1) as usize;
    let mut rows = RenderExtractor::new(rows, rows);
    for ticks in [1, 1, 2, 3, 1] {
        game.step_ticks(ticks)?;
        let page = game.session.world().latest().unwrap();
        let stands = |entity: Entity, alpha| {
            let handle = game
                .session
                .world()
                .runtime()
                .handle(entity.stable())
                .unwrap();
            let showing = game.standing(&page).showing(alpha, None);
            let stood = showing.place::<Transform3d>(handle, entity).unwrap();
            stood.pose.position
        };
        solids.extract(&mut rows, &page, game.published_view());
        let frame = rows.frame();
        for entity in [runner, flag] {
            let row = frame.ids().iter().position(|id| *id == entity.0).unwrap();
            let drawn = [frame.previous()[row], frame.current()[row]];
            let stood = [0.0, 1.0].map(|alpha| stands(entity, alpha));
            for (drawn, stood) in drawn.iter().zip(stood) {
                let near = drawn.iter().zip(stood).all(|(a, b)| (a - b).abs() < 1e-3);
                assert!(near, "after {ticks} ticks: {drawn:?}, not {stood:?}");
            }
        }
        let [from, to] = [0.0, 1.0].map(|alpha| stands(runner, alpha)[0]);
        assert!(
            (to - from - 1.0).abs() < 1e-3,
            "one tick apart: {from} {to}"
        );
        assert_eq!(solids.retained.borrow().swinging, [flag]);
    }
    Ok(())
}

/// The rows of a tick have a thing where the rules have it, so each picture places what a drawn
/// hand holds, what is on its way out of one and what a figure that is still turning wears.
#[test]
fn a_picture_places_what_a_figure_holds() -> crate::Result {
    use crate::{frame::standing::Carried, prelude::*};

    let mut game = Game::new("Hand")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::default());
        })
        .test()?;
    let mut cube = || game.spawn((Transform3d::ORIGIN, Model::cuboid(1, 1, 1)));
    let [person, hand, torch, flame, hat, thrown, crate_] = [
        cube()?,
        cube()?,
        cube()?,
        cube()?,
        cube()?,
        cube()?,
        cube()?,
    ];
    game.run(move |mut entities: Entities<'_>| {
        let parts = [(hand, person), (hat, person), (torch, hand), (flame, torch)];
        for (part, whole) in parts {
            entities
                .attach(part)
                .to(whole)
                .keep_local(Transform3d::ORIGIN);
        }
    })?;
    game.step()?;
    let page = game.session.world().latest().unwrap();
    let placed = |looks: &Looks| {
        let showing = game.standing(&page).showing(0.5, Some(&looks.poses));
        elsewhere(looks, showing, &[])
    };
    let sorted = |mut of: Vec<Entity>| {
        of.sort_unstable();
        of
    };
    let at = Carried {
        at: glam::Vec3::Y,
        turn: glam::Quat::IDENTITY,
    };
    let mut looks = Looks::default();
    assert_eq!(placed(&looks), []);
    looks.poses.sockets.insert(hand, at);
    assert_eq!(placed(&looks), sorted(vec![torch, flame]));
    looks.poses.eased.insert(thrown, at);
    assert_eq!(placed(&looks), sorted(vec![torch, flame, thrown]));
    looks.poses.turning.insert(person, 0.3);
    assert_eq!(
        placed(&looks),
        sorted(vec![hand, hat, torch, flame, thrown])
    );
    assert!(!placed(&looks).contains(&crate_));
    Ok(())
}

/// A row starts where the last tick's row ended, in the tick a thing is let go, taken up or
/// changes places with its parent too, and all that hangs on nothing settles.
#[test]
fn a_row_goes_on_from_the_last_one_when_what_it_hangs_from_changes() -> crate::Result {
    use crate::prelude::*;

    /// The cart and its load.
    #[derive(Resource, Default)]
    struct Pair(Option<Entity>, Option<Entity>);

    #[expect(clippy::needless_pass_by_value, reason = "rules take what they read")]
    fn haul(
        pair: Res<'_, Pair>,
        mut poses: Query<'_, &mut Transform3d>,
        mut entities: Entities<'_>,
        tick: Tick,
    ) {
        let Pair(Some(cart), Some(load)) = *pair else {
            return;
        };
        let now = |at| tick.number() == Tick::test(at).number();
        if tick.number() < Tick::test(9).number() {
            let at = poses.get_mut(cart).expect("a cart");
            at.position.x += num(1.0);
            at.turn_y(Angle::degrees(40));
        }
        if now(2) {
            entities.attach(load).to(cart).keep_world();
        }
        if now(4) {
            // Each hangs on the other in turn, and nothing between.
            entities.detach(load).keep_world();
            entities.attach(cart).to(load).keep_world();
        }
        if now(6) {
            entities.detach(cart).keep_world();
            entities.attach(load).to(cart).keep_world();
        }
        if now(8) {
            entities.detach(load).keep_world();
        }
    }

    let mut game = Game::new("Yard")
        .resource(Pair::default())
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::default());
            scene.rules(haul);
        })
        .test()?;
    let cube = || Model::cuboid(1, 1, 1);
    let cart = game.spawn((Transform3d::ORIGIN, cube()))?;
    let load = game.spawn((Transform3d::at(0, 1, -2), cube()))?;
    game.set_resource(Pair(Some(cart), Some(load)))?;
    let capacity = u32::try_from(game.session.world().read().capacity()).unwrap();
    let solids = Solids::of(
        game.render_setup(),
        capacity,
        Reconstruction::Off,
        1 << 27,
        (None, nothing()),
    );
    let rows = (capacity * POOLS + 1) as usize;
    let mut rows = RenderExtractor::new(rows, rows);
    let mut last = [None; 2];
    for tick in 1..=10 {
        game.step()?;
        solids.extract(
            &mut rows,
            &game.session.world().latest().unwrap(),
            game.published_view(),
        );
        let frame = rows.frame();
        for (entity, last) in [cart, load].into_iter().zip(&mut last) {
            let row = frame.ids().iter().position(|id| *id == entity.0).unwrap();
            let (from, at) = (frame.previous()[row], frame.current()[row]);
            let ended: [f32; 3] = last.replace(at).unwrap_or(from);
            let near = from.iter().zip(ended).all(|(a, b)| (a - b).abs() < 1e-3);
            assert!(near, "tick {tick}: {entity:?} from {from:?}, not {ended:?}");
            assert!(
                tick < 10 || at.map(f32::to_bits) == from.map(f32::to_bits),
                "{entity:?} slides: {from:?} {at:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_single_stable_slab_reaches_every_player_horizon() {
    let players = [
        [-79_000.0, 4.0, 1.0],
        [95_000.0, 1.0, -2.0],
        [-250.0, 90.0, 4.0],
    ];
    let slab = Slab::FIRST.enclosing(players.into_iter(), players[0]);
    for [x, y, z] in players {
        let needed = Slab::needed(y);
        for (p, c) in [x, z].into_iter().zip(slab.centre) {
            assert!((p - c).abs() + needed <= slab.half_width);
        }
    }
    assert_eq!(slab.enclosing(players.into_iter().rev(), players[1]), slab);
}

#[test]
fn the_ground_reaches_the_horizon_and_goes_with_a_far_camera() {
    let mut slab = Slab::FIRST;
    // A walk, a hill, a mountain, an airliner and the edge of space.
    for (height, clear) in [
        (0.0, 1.0),
        (1.7, 8.0),
        (30.0, 7.9),
        (300.0, 3.0),
        (2_000.0, 2.0),
        (11_000.0, 2.0),
        (70_000.0, 1.0),
    ] {
        slab = slab.under([0.0, height, 0.0]);
        let up = f64::from(height.min(HIGHEST_AIR));
        let radius = f64::from(EARTH_RADIUS);
        let dip = (radius / (radius + up)).acos();
        let edge = f64::from(height).atan2(f64::from(slab.half_width));
        assert!(edge * clear <= dip, "{height} m up: {edge} under {dip}");
        assert!(slab.far([0.0, height, 0.0]) >= slab.half_width * 1.42);
    }
    // Higher yet it is as wide as a row can be.
    slab = slab.under([0.0, 1e6, 0.0]);
    assert_eq!(slab.half_width.to_bits(), Slab::WIDEST.to_bits());
    // Back down it is a small slab again, laid anew once and then left alone.
    let low = slab.under([0.0, 2.0, 0.0]);
    assert!(low.half_width <= 2.0 * Slab::FIRST.half_width, "{low:?}");
    assert_eq!(low.laid, slab.laid + 1);
    assert_eq!(low.under([7_900.0, 2.0, 0.0]), low);
    // A run in a straight line never comes near an edge.
    let mut slab = low;
    for x in 0..2_000 {
        let eye = [x as f32 * 500.0, 2.0, 0.0];
        slab = slab.under(eye);
        assert!((eye[0] - slab.centre[0]).abs() <= slab.half_width / 4.0);
    }
    assert!(slab.laid < 600, "{slab:?}");
}

#[test]
fn a_cut_starts_a_new_life_and_none_is_empty() {
    assert_ne!(life(3, 0, false), life(3, 1, false));
    assert_ne!(life(3, 1, false), life(4, 1, false));
    assert_ne!(life(3, 1, false), life(3, 1, true));
    assert_ne!(life(0, 0, false), 0);
}

#[test]
fn a_glow_outshines_a_white_surface_at_noon_and_at_night() {
    let glow = Material::glowing(crate::Color::WHITE);
    for height in [60.0, 5.0, -10.0] {
        let sky = Sky::clear().sun(height, 0.0);
        let white = sky.daylight() / std::f32::consts::PI;
        let shine = Covered::from(glow)
            .record(white_in(sky), &mut nothing())
            .emissive_cutoff[0];
        assert!(
            shine > white && shine < white * 1.5,
            "{height}: {shine} over {white}"
        );
    }
    assert_eq!(
        Covered::from(Material::matte(crate::Color::WHITE))
            .record(9e4, &mut nothing())
            .emissive_cutoff,
        [0.0; 4]
    );
}

#[test]
fn a_lamp_gives_its_lumens_and_its_model_shines_as_bright() {
    let bulb = LightLook3d {
        entity: Some(Entity(1)),
        at: [0.0; 3],
        color: crate::Color::WHITE,
        lumens: 800.0,
        reach: 6.0,
        toward: None,
        angle: std::f32::consts::TAU,
        body: [[0.1, 0.0, 0.0], [0.0, 0.1, 0.0], [0.0, 0.0, 0.1]],
        surface: std::f32::consts::PI * 0.04,
        carried: None,
        glow: true,
        made: crate::ids::location::Made::default(),
    };
    let round = lamp(&bulb);
    assert!((round.candela[0] - 63.66).abs() < 0.1, "{round:?}");
    assert!(round.cone.is_none());
    let spot = lamp(&LightLook3d {
        toward: Some([0.0, -1.0, 0.0]),
        angle: 0.5,
        ..bulb
    });
    assert!(spot.candela[0] > round.candela[0] * 20.0, "{spot:?}");
    let glow = Material::glowing(crate::Color::WHITE);
    let shine = |lumens| {
        lamp_record(
            &glow.into(),
            &LightLook3d { lumens, ..bulb },
            0.0,
            &mut nothing(),
        )
        .emissive_cutoff[0]
    };
    assert!((shine(8.0) - 20.26).abs() < 0.1, "{}", shine(8.0));
    assert!(shine(0.0) < f32::EPSILON, "a lamp that is out is dark");
    assert!(shine(1e6) <= MOST_SHINE);
}

#[test]
fn the_stars_keep_their_order_and_the_faint_ones_gain_most() {
    let mut order: Vec<_> = (0..HARVARD_1908.len()).collect();
    order.sort_by(|a, b| HARVARD_1908[*a][3].total_cmp(&HARVARD_1908[*b][3]));
    assert!(order.is_sorted_by(|a, b| STARS[*a][3] <= STARS[*b][3]));
    let (faintest, brightest) = (order[0], order[order.len() - 1]);
    let gain = |star: usize| STARS[star][3] / HARVARD_1908[star][3];
    assert!(gain(faintest) > gain(brightest) && gain(brightest) > 10.0);
    assert!(STARS[brightest][3] < 1e-3, "within what the renderer takes");
}

#[test]
fn the_night_glows_and_any_sky_is_drawn() {
    let light = |sky| {
        air(sky, None, 0.0, 0.0, 0.0)
            .expect("a valid sky")
            .nightglow_active()
    };
    assert!(!light(Sky::clear()));
    assert!(light(Sky::night()));
    let odd = Sky {
        haze: f32::NAN,
        moon: -4.0,
        land: Some(crate::Color::rgb(9.0, -1.0, 0.5)),
        ..Sky::night().sun(f32::INFINITY, f32::NAN)
    };
    assert!(!light(odd));
}
