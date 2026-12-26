//! Five yards that say what a tick costs: a thousand bodies that touch nothing, that stand in stacks,
//! that lie about on every kind of ground and that settle in one pile, and a town with its cars and
//! its people. Nothing in the first four is allowed to sleep, so what they cost is a thousand awake.

use thrum_core::profile::Number as N;
use thrum_dynamics3d::{
    Body, BodyShape, Car, CarEntry, FixedLevel, PieceBuilder, Turn, Vector3, Wish,
};

use super::{Scene, World, cuboid, fallen, n, sine, weighing};
use crate::{asymmetric_compound, build_cost_world, turn, v, wp4};

/// How many bodies each of the first four yards has.
const COUNT: usize = 1000;

/// Boxes, balls, capsules and things of three parts, six metres apart in the air.
pub(super) const FREE: Scene = Scene {
    name: "free",
    level: || FixedLevel::assemble(&[]),
    build: |world| world.bodies = build_cost_world(COUNT),
    act: |_, world| {
        for entry in &mut world.bodies {
            entry.body.apply_force(v(0.5, 1.0, -0.25));
        }
    },
    holds: |world| world.contacts.is_empty(),
    awake: true,
    ..Scene::PLAIN
};

/// A hundred stacks of ten crates.
pub(super) const STACKED: Scene = Scene {
    name: "stacked",
    level: || FixedLevel::assemble(&[slab(v(0.0, -0.5, 0.0), [30.0, 0.5, 30.0])]),
    build: |world| {
        for at in 0..COUNT {
            let at = u16::try_from(at).expect("a thousand");
            world.add(crate_at(stack_place(at)));
        }
    },
    holds: |world| {
        (0..).zip(&world.bodies).all(|(at, entry)| {
            let off = entry.body.position - stack_place(at);
            off.length() < n(0.05)
        })
    },
    awake: true,
    ..Scene::PLAIN
};

/// Bodies of four shapes, each on its own piece of box floor, mesh slope or rolling terrain, among
/// four sensors.
pub(super) const MIXED: Scene = Scene {
    name: "mixed",
    level: wp4::build_wp4_cost_level,
    build: |world| world.bodies = wp4::build_wp4_cost_world(COUNT),
    holds: |world| {
        world
            .bodies
            .iter()
            .all(|entry| entry.body.position.y > n(-60.0))
    },
    awake: true,
    ..Scene::PLAIN
};

/// Half the width of the pit that the pile falls into.
const PIT: f32 = 4.5;

/// Boxes, balls, capsules and things of three parts, dropped into one pit.
pub(super) const PILE: Scene = Scene {
    name: "pile",
    level: || {
        let wide = PIT + 0.5;
        FixedLevel::assemble(&[
            slab(v(0.0, -0.5, 0.0), [wide, 0.5, wide]),
            slab(v(-wide, 10.0, 0.0), [0.5, 10.0, wide]),
            slab(v(wide, 10.0, 0.0), [0.5, 10.0, wide]),
            slab(v(0.0, 10.0, -wide), [wide, 10.0, 0.5]),
            slab(v(0.0, 10.0, wide), [wide, 10.0, 0.5]),
        ])
    },
    build: |world| {
        let shapes = [
            BodyShape::Sphere { radius: n(0.35) },
            BodyShape::Capsule {
                half_height: n(0.3),
                radius: n(0.25),
            },
            cuboid(0.8, 0.6, 0.7),
            cuboid(0.6, 0.6, 0.6),
            BodyShape::Compound(asymmetric_compound()),
        ];
        for at in 0..COUNT {
            let near = |step: usize, of: usize| n(((at * step) % of) as f32 / of as f32 - 0.5);
            let (column, row, layer) = (at % 8, at / 8 % 8, at / 64);
            let place = Vector3::new(
                n(column as f32 * 1.05 - 3.675) + near(37, 11) * n(0.2),
                n(layer as f32 * 1.1 + 0.8),
                n(row as f32 * 1.05 - 3.675) + near(53, 13) * n(0.2),
            );
            // One in ten has three parts, and the others take turns.
            let shape = if at % 10 == 9 { 4 } else { at % 4 };
            let facing = turn(0.8, 0.2, -0.4, 0.3);
            let body = Body::solid(shapes[shape].clone(), N::ONE, place, facing);
            world.add(body.expect("a body"));
        }
    },
    holds: |world| {
        world.bodies.iter().all(|entry| {
            let at = entry.body.position;
            at.y > N::ZERO && at.x.abs().max(at.z.abs()) < n(PIT)
        })
    },
    awake: true,
    ..Scene::PLAIN
};

/// Four streets each way between blocks of houses. Sixteen cars drive round in them, twenty-eight
/// people walk and twelve have been knocked down, among four hundred crates and barrels.
pub(super) const TOWN: Scene = Scene {
    name: "town",
    level: town_level,
    build: town,
    act: town_act,
    holds: |world| {
        world.gap < n(0.15)
            && world.bodies.iter().all(|entry| {
                let at = entry.body.position;
                at.y > n(-0.5) && at.x.abs().max(at.z.abs()) < n(80.0)
            })
    },
    ..Scene::PLAIN
};

fn slab(at: Vector3, half: [f32; 3]) -> thrum_dynamics3d::Piece {
    let [x, y, z] = half;
    let edges = [v(x, 0.0, 0.0), v(0.0, y, 0.0), v(0.0, 0.0, z)];
    let slab = PieceBuilder::default().solid_box(0, at, edges);
    slab.expect("a box")
}

fn crate_at(place: Vector3) -> Body {
    Body::solid(cuboid(1.0, 1.0, 1.0), N::ONE, place, Turn::IDENTITY).expect("a crate")
}

/// Where a crate stands, by its number: ten to a stack, a hundred stacks five metres apart.
fn stack_place(at: u16) -> Vector3 {
    let (stack, high) = (at / 10, at % 10);
    v(
        f32::from(stack % 10) * 5.0 - 22.5,
        f32::from(high) + 0.5,
        f32::from(stack / 10) * 5.0 - 22.5,
    )
}

/// Blocks of houses are 40 m from one to the next, and a street is 12 m wide.
const BLOCK: f32 = 40.0;
const WALKERS: u8 = 28;
const FALLEN: u8 = 12;
const DRIVEN: u8 = 16;

fn town_level() -> FixedLevel {
    let mut pieces = vec![slab(v(0.0, -0.5, 0.0), [90.0, 0.5, 90.0])];
    for at in 0..9_u8 {
        let place = |n: u8| (f32::from(n) - 1.0) * BLOCK;
        let (x, z) = (place(at % 3), place(at / 3));
        // The pavement with its kerb, and four houses on it.
        pieces.push(slab(v(x, 0.06, z), [14.0, 0.06, 14.0]));
        for house in 0..4_u8 {
            let side = |n: u8| f32::from(n) * 12.0 - 6.0;
            let place = v(x + side(house % 2), 4.0, z + side(house / 2));
            pieces.push(slab(place, [5.0, 4.0, 5.0]));
        }
    }
    FixedLevel::assemble(&pieces)
}

fn town(world: &mut World) {
    for at in 0..DRIVEN {
        // Eight streets, two cars to each, those after the fourth along X.
        let mut car = Car::new(n(1.5), n(2.6), n(0.34));
        car.settle();
        let (lane, behind) = (
            f32::from(at % 4) * BLOCK - 60.0,
            f32::from(at / 4 % 2) * 40.0,
        );
        let (place, facing) = if at < 8 {
            (v(lane, 0.8, 70.0 - behind), Turn::IDENTITY)
        } else {
            (v(70.0 - behind, 0.8, lane), turn(1.0, 0.0, 1.0, 0.0))
        };
        world.add(weighing(1200.0, cuboid(1.7, 0.7, 4.0), place, facing));
        let id = world.bodies.last().expect("the car's body").id;
        world.cars.push(CarEntry { id, car });
    }
    for at in 0..WALKERS {
        let shape = BodyShape::Capsule {
            half_height: n(0.55),
            radius: n(0.35),
        };
        let (place, _) = walk(at, 0);
        let person = weighing(70.0, shape, place, Turn::IDENTITY);
        world.add(person.with_upright());
    }
    for at in 0..400_u16 {
        // Stacks of five on the pavements before the houses, crates and barrels in turn.
        let (stack, high) = (at / 5, f32::from(at % 5));
        let block = |n: u16| (f32::from(n) - 1.0) * BLOCK;
        let (x, z) = (block(stack % 9 % 3), block(stack % 9 / 3));
        let along = f32::from(stack / 9) * 1.6 - 6.4;
        let place = v(x + along, 0.12 + 0.4 + high * 0.8, z + 12.6);
        world.add(weighing(20.0, cuboid(0.8, 0.8, 0.8), place, Turn::IDENTITY));
    }
    let limbs = fallen::person();
    for at in 0..FALLEN {
        let place = v(
            f32::from(at % 4) * BLOCK - 58.0,
            0.0,
            f32::from(at) * 0.9 - 5.0,
        );
        world.people.push(fallen::Person::struck(
            u128::from(at) + 1000,
            &limbs,
            (place, Vector3::ZERO),
            v(f32::from(at % 3) * 40.0 - 40.0, 10.0, 60.0),
        ));
    }
}

/// Where somebody is to be at a tick, and how fast they go there: round a block, on its pavement.
fn walk(at: u8, tick: u32) -> (Vector3, Vector3) {
    let block = |n: u8| (f32::from(n) - 1.0) * BLOCK;
    let (x, z) = (block(at % 9 % 3), block(at % 9 / 3));
    let seconds = n(tick as f32) / n(60.0) + n(f32::from(at) * 7.0);
    // Seventeen metres from the middle, so on the street beside the kerb, at 1.4 m/s.
    let share = seconds * n(1.4 / (17.0 * std::f32::consts::TAU));
    let (ahead, across) = (sine(share + n(0.25)), sine(share));
    let place = Vector3::new(n(x) + ahead * n(17.0), n(0.9), n(z) + across * n(17.0));
    (place, Vector3::new(-across, N::ZERO, ahead) * n(1.4))
}

fn town_act(tick: u32, world: &mut World) {
    for (at, entry) in (0_u8..).zip(&mut world.cars) {
        let time = tick + u32::from(at) * 23;
        let steer = sine(n(time as f32) * n(0.006));
        let brakes = time % 300 > 260;
        entry.car.wish = Wish {
            gas: if brakes { N::ZERO } else { n(0.5) },
            brake: if brakes { N::ONE } else { N::ZERO },
            steer: steer * n(0.35),
            handbrake: false,
        };
    }
    for at in 0..WALKERS {
        let body = world.body(usize::from(DRIVEN + at));
        let (place, going) = walk(at, tick);
        let back = place - body.position;
        let want = going + Vector3::new(back.x, N::ZERO, back.z).max_length(n(1.0));
        body.linear = Vector3::new(want.x, body.linear.y, want.z);
        body.wake();
    }
}

/// A vector no longer than a length.
trait MaxLength {
    fn max_length(self, most: N) -> Self;
}

impl MaxLength for Vector3 {
    fn max_length(self, most: N) -> Self {
        let length = self.length();
        if length > most {
            self * (most / length)
        } else {
            self
        }
    }
}
