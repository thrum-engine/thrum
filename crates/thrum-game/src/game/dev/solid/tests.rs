//! What a picture says is solid, what a tick asked and what the game itself marked.

use serde_json::json;

use super::*;
use crate::prelude::*;

const WALLS: Layer = Layer::new("walls of the yard");
const GUARDS: Layer = Layer::new("guards of the yard");

fn attached(mut game: TestGame) -> (TestGame, std::net::TcpListener) {
    let tool = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    game.__dev_connect(tool.local_addr().unwrap()).unwrap();
    for label in ["walls of the yard", "guards of the yard"] {
        game.session.world_mut().label_layer(label);
    }
    (game, tool)
}

fn solid(game: &TestGame) -> Solid {
    let page = game.session.world().latest().unwrap();
    game.dev_solid(&page, game.standing(&page).showing(1.0, None))
}

/// Two bodies come to a stop between two pictures, and a guard looks along the wall.
fn flat() -> Result<TestGame> {
    fn build(mut level: LevelMut2d<'_>) {
        for y in [0.0, 1.0, 2.0] {
            level.add_rect(Rect::centered(vec2(4.5, num(y) + 0.5), 1, 1), WALLS);
        }
    }
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a rule takes its parameters by value"
    )]
    fn look(space: Space2d<'_>, guards: Query<'_, (&Transform2d, &Collider2d)>) {
        for (at, _) in &guards {
            let to = at.position + vec2(10, 0);
            let _ = space.ray(at.position, to).on(WALLS).first_hit();
            sketch::line(at.position, to, "looks");
        }
        // Whoever asks and never reads the answer has asked nothing.
        drop(space.nearest(Vec2::ZERO));
        let _ = space.within(Vec2::ZERO, 0.25).on(WALLS).count();
    }
    let mut game = Game::new("Yard")
        .scene(|scene: &mut Scene| {
            scene.on_enter(build);
            scene.rules(look);
            scene.each_frame(|| sketch::point([1.0, 2.0], "here"));
        })
        .test()?;
    game.spawn((Transform2d::at(1, 1.5), Collider2d::rect(1.5, 2).on(GUARDS)))?;
    Ok(game)
}

#[test]
fn a_picture_has_what_is_solid_where_it_stands_by_layer() -> Result {
    let (mut game, _tool) = attached(flat()?);
    game.step()?;
    game.draw(0.1)?;
    let seen = solid(&game);
    assert_eq!(
        seen.kinds,
        [((Does::Stands, WALLS), 1), ((Does::Rules, GUARDS), 1)].into(),
        "three tiles that make one wall are one"
    );
    let Shape::Flat { at, half, .. } = seen.things[0].shapes[0] else {
        panic!("a rectangle")
    };
    assert_eq!((at, half), ([1.0, 1.5], [0.75, 1.0]));

    let told = game.dev_solid_told(&seen, [0.0; 2], |at, _| match at.0 {
        Spot::Flat(at) => Some(at),
        Spot::Deep(_) => None,
    });
    assert_eq!(told["colliders_in_sight"], 1);
    let [guard] = told["in_sight"].as_array().unwrap().as_slice() else {
        panic!("{told}")
    };
    assert_eq!(guard["layer"], "guards of the yard");
    assert_eq!(guard["shape"], json!({"rect": [1.5, 2.0]}));
    Ok(())
}

#[test]
fn a_picture_has_what_the_last_tick_asked_and_the_marks_of_the_game() -> Result {
    let (mut game, _tool) = attached(flat()?);
    game.step_ticks(3)?;
    game.draw(0.1)?;
    let told = game.dev_solid_told(&solid(&game), [0.0; 2], |_, _| None);
    let [ray, near] = told["asked"].as_array().unwrap().as_slice() else {
        panic!("{told}")
    };
    assert_eq!(
        (&ray["call"], &near["call"]),
        (&json!("ray"), &json!("within"))
    );
    assert_eq!((&ray["times"], &ray["times_met"]), (&json!(1), &json!(1)));
    assert_eq!(ray["met"][0]["layer"], "walls of the yard");
    assert_eq!(ray["met"][0]["at"], json!([4.0, 1.5]));
    assert!(ray["rule"].as_str().unwrap().contains("look"), "{ray}");
    assert_eq!(
        (&near["times_met"], &near["radius"]),
        (&json!(0), &json!(0.25))
    );

    let marks: Vec<_> = told["marks"].as_array().unwrap().iter().collect();
    assert_eq!(marks.len(), 2, "{told}");
    assert_eq!(
        (&marks[0]["name"], &marks[1]["name"]),
        (&json!("looks"), &json!("here"))
    );
    // Another picture of the same tick has one mark of the frame function and not two.
    game.draw(0.1)?;
    assert_eq!(solid(&game).left[1].sketches.len(), 1);
    Ok(())
}

#[test]
fn a_mark_whose_name_asks_something_is_kept_and_so_is_the_count_of_a_crowd() -> Result {
    struct Seen<'t>(Space2d<'t>);
    impl std::fmt::Display for Seen<'_> {
        fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(to, "sees {}", self.0.within(Vec2::ZERO, 2).count())
        }
    }
    fn mark(space: Space2d<'_>) {
        sketch::point(Vec2::ZERO, Seen(space));
        for _ in 0..1000 {
            let _ = space.within(Vec2::ZERO, 1).count();
        }
    }
    fn screen() {
        for _ in 0..600 {
            sketch::point([0.0; 2], "here");
        }
    }
    let mut game = Game::new("Names")
        .scene(|scene: &mut Scene| {
            scene.rules(mark);
            scene.each_frame(screen);
        })
        .test()?;
    game.spawn((Transform2d::at(0, 1), Collider2d::circle(0.5)))?;
    let (mut game, _tool) = attached(game);
    game.step_ticks(2)?;
    game.draw(0.1)?;
    game.draw(0.1)?;
    let [of_tick, of_picture] = solid(&game).left;
    assert_eq!(of_tick.sketches[0].1.name, "sees 1");
    // The name asked one of them.
    assert_eq!((of_tick.asked.len(), of_tick.more), (512, [1001 - 512, 0]));
    // A tick that is played again after a jump back asks once more, and not beside the first time.
    game.rewind(1)?;
    game.step()?;
    let [again, _] = solid(&game).left;
    assert_eq!((again.asked.len(), again.more), (512, [1001 - 512, 0]));
    assert_eq!((of_picture.sketches.len(), of_picture.more), (512, [0, 88]));
    Ok(())
}

#[test]
fn nothing_is_kept_without_a_tool() -> Result {
    fn look(space: Space2d<'_>) {
        assert!(!crate::fault::seen::listens());
        let _ = space.nearest(Vec2::ZERO).first();
    }
    let mut game = Game::new("Alone")
        .scene(|scene: &mut Scene| {
            scene.rules(look);
        })
        .test()?;
    game.step()?;
    Ok(())
}

#[test]
fn a_deep_shape_is_as_the_physics_have_it_and_says_what_it_does() -> Result {
    let game = Game::new("Hall")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0, 3.0, 14.0], [0.0, 2.0, 0.0]));
            scene.ground(Ground::flat().on(WALLS));
            scene.rules(physics3d::step);
        })
        .test()?;
    let (mut game, _tool) = attached(game);
    let guard = Collider3d::capsule(0.5, 2).standing().on(GUARDS);
    game.spawn((Transform3d::at(0, 0, 0), guard))?;
    game.spawn((Transform3d::at(3, 0, 0), guard.sensor()))?;
    let block = (Body3d::dynamic(), Collider3d::cuboid(1, 2, 3).on(WALLS));
    game.spawn((Transform3d::at(6, 9, 0), block.0, block.1))?;
    game.step()?;
    let seen = solid(&game);
    let does: Vec<_> = seen
        .kinds
        .iter()
        .map(|((does, _), count)| (*does, *count))
        .collect();
    assert_eq!(
        does,
        [
            (Does::Stands, 1),
            (Does::Rules, 1),
            (Does::Body, 1),
            (Does::Sensor, 1)
        ]
    );
    let told = game.dev_solid_told(&seen, [0.0; 2], |at, _| match at.0 {
        Spot::Deep([x, y, _]) => Some([x, y]),
        Spot::Flat(_) => None,
    });
    let shapes: Vec<_> = (0..3).map(|at| &told["in_sight"][at]["shape"]).collect();
    assert_eq!(shapes[0], &json!({"capsule": [0.5, 2.0]}));
    assert_eq!(shapes[2], &json!({"cuboid": [1.0, 2.0, 3.0]}));
    Ok(())
}

#[test]
fn a_shape_of_the_plane_on_a_turned_entity_is_where_a_ray_meets_it() -> Result {
    /// From each of the four sides on which the circle could be.
    fn look(space: Space2d<'_>) {
        for way in [vec2(1, 0), vec2(0, 1), vec2(-1, 0), vec2(0, -1)] {
            let _ = space.ray(way * 20, Vec2::ZERO).on(GUARDS).first_hit();
        }
    }
    let mut game = Game::new("Turned")
        .scene(|scene: &mut Scene| {
            scene.camera(Camera3d::looking_at([0.0, 9.0, 14.0], [0.0; 3]));
            scene.rules(look);
        })
        .test()?;
    let at = Transform3d::at(0, 2, 0)
        .turned_y(Angle::degrees(90))
        .scaled(2);
    game.spawn((at, Collider2d::circle(0.5).offset(3, 0).on(GUARDS)))?;
    let (mut game, _tool) = attached(game);
    game.step()?;
    game.draw(0.1)?;
    let seen = solid(&game);
    // Six metres off and a metre in radius, along -z alone.
    let asked = seen.left[0].asked.iter();
    let met: Vec<_> = asked
        .flat_map(|(_, asked)| asked.met.iter().map(|met| met.at))
        .collect();
    let [Place(Spot::Flat([across, along]))] = met.as_slice() else {
        panic!("{met:?}")
    };
    assert!(
        across.abs() < 1.0e-3 && (along + 7.0).abs() < 1.0e-3,
        "{met:?}"
    );
    let Shape::Flat { at, half, .. } = seen.things[0].shapes[0] else {
        panic!("a circle")
    };
    assert!(
        at[0].abs() < 1.0e-3 && (at[1] + 6.0).abs() < 1.0e-3,
        "{at:?}"
    );
    assert_eq!((half, seen.things[0].height), ([1.0; 2], 2.0));
    let told = game.dev_solid_told(&seen, [0.0; 2], |at, _| match at.0 {
        Spot::Flat(at) => Some(at),
        Spot::Deep(_) => None,
    });
    assert_eq!(told["in_sight"][0]["pixel"][1], -6.0, "{told}");
    Ok(())
}

#[test]
fn the_picture_joins_stacked_walls_but_keeps_each_one_way_top_and_segment() {
    use crate::space::planar;
    use thrum_sim2d::Shape as Fixed;
    let wall = |y: i32, one_way| {
        (
            WALLS,
            Fixed::Box {
                minimum: planar(vec2(0, y)),
                maximum: planar(vec2(2, y + 1)),
            },
            one_way,
        )
    };
    let edges = outlines(
        [
            wall(1, false),
            wall(1, true),
            wall(0, false),
            wall(0, true),
            (
                WALLS,
                Fixed::Capsule {
                    start: planar(vec2(4, 2)),
                    end: planar(vec2(8, 2)),
                    radius: Num::ZERO.0,
                },
                false,
            ),
            (
                WALLS,
                Fixed::Circle {
                    centre: planar(vec2(1, -2)),
                    radius: num(0.75).0,
                },
                false,
            ),
        ]
        .into_iter(),
    );
    assert_eq!(edges.len(), 5);
    let flat = |index: usize| {
        let thing = &edges[index];
        let [
            Shape::Flat {
                at, half, round, ..
            },
        ] = thing.shapes.as_slice()
        else {
            panic!("a single outline")
        };
        (thing.does, *at, *half, *round)
    };
    assert_eq!(flat(0), (Does::Stands, [6.0, 2.0], [2.01, 0.01], 0.01));
    assert_eq!(flat(1), (Does::Stands, [1.0, -2.0], [0.75; 2], 0.75));
    assert_eq!(flat(2), (Does::Stands, [1.0, 1.0], [1.0; 2], 0.0));
    assert_eq!(flat(3), (Does::OneWay, [1.0, 0.5], [1.0, 0.5], 0.0));
    assert_eq!(flat(4), (Does::OneWay, [1.0, 1.5], [1.0, 0.5], 0.0));
}
