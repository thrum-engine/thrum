//! Whoever helps with a step, and in whatever order they take their shares, it gives the same bits.
use thrum_core::{
    StableId,
    profile::{Digest, Number as N, StateEncode},
    sim::Executor,
};
use thrum_dynamics3d::{
    Body, BodyEntry, BodyShape, BodyStep, ContactEvent, Contacts, FixedLevel, Heightfield, Joined,
    Joint, JointEntry, JointId, JointKind, LevelInput, PieceBuilder, Settings, Turn, Vector3,
};

const TICKS: u64 = 60;

fn n(x: f32) -> N {
    N::literal(x)
}

fn v(x: f32, y: f32, z: f32) -> Vector3 {
    Vector3::new(n(x), n(y), n(z))
}

/// A hollow in uneven ground, so that what falls in lies on many triangles and on each other.
fn hollow() -> FixedLevel {
    let heights = (0..17 * 17).map(|at| {
        let [x, z] = [at % 17 - 8, at / 17 - 8].map(N::from_i32);
        (x * x + z * z) * n(0.06) + N::from_i32((at * 7) % 5) * n(0.04)
    });
    let field = Heightfield::new(17, 17, N::ONE, v(-8.0, 0.0, -8.0), heights.collect());
    let piece = PieceBuilder::default().heightfield(0, field.expect("a field"));
    FixedLevel::assemble(&[piece.expect("a piece")])
}

/// Two hundred balls, pills and boxes in the air over it, some of them joined, a sensor that they fall
/// through and a paddle that sweeps through where they land.
fn heap() -> (Vec<BodyEntry>, Vec<JointEntry>) {
    let entry = |id, body| BodyEntry {
        id: StableId(id),
        body,
    };
    let mut bodies = Vec::new();
    for at in 0..200_i32 {
        let shape = match at % 3 {
            0 => BodyShape::Sphere { radius: n(0.3) },
            1 => BodyShape::Capsule {
                half_height: n(0.25),
                radius: n(0.2),
            },
            _ => BodyShape::Cuboid {
                half_extents: v(0.3, 0.2, 0.25),
            },
        };
        let [x, y, z] = [at % 5 - 2, at / 25, at / 5 % 5 - 2].map(N::from_i32);
        let lean = N::from_i32(at % 7) * n(0.01);
        let place = Vector3::new(x * n(0.75) + lean, y * n(0.7) + n(1.6), z * n(0.75) - lean);
        let mut body = Body::solid(shape, n(200.0), place, Turn::IDENTITY).expect("a body");
        body.restitution = if at % 10 == 0 { n(0.4) } else { N::ZERO };
        // Out of the order in which they lie, so that the order of identities is another.
        bodies.push(entry(
            u128::try_from(at * 77 % 200).expect("an identity"),
            body,
        ));
    }
    let box_of = |x, y, z| BodyShape::Cuboid {
        half_extents: v(x, y, z),
    };
    let mut sensor = Body::fixed(box_of(3.0, 0.2, 3.0), v(0.0, 1.5, 0.0), Turn::IDENTITY);
    let mut paddle = Body::kinematic(box_of(0.2, 0.6, 3.0), v(-3.5, 0.8, 0.0), Turn::IDENTITY);
    if let (Ok(sensor), Ok(paddle)) = (&mut sensor, &mut paddle) {
        sensor.sensor = true;
        paddle.linear = v(2.5, 0.0, 0.0);
    }
    bodies.push(entry(300, sensor.expect("a sensor")));
    bodies.push(entry(301, paddle.expect("a paddle")));
    let joints = (0..10).map(|at| {
        let [a, b] = [at * 5 + 60, at * 5 + 61].map(|at| &bodies[at]);
        let between = (a.body.position + b.body.position) / n(2.0);
        let frames = [a, b].map(|held| thrum_dynamics3d::Frame {
            at: held.body.turn.unrotate(between - held.body.position),
            turn: Turn::IDENTITY,
        });
        JointEntry {
            id: JointId {
                owner: b.id,
                slot: 0,
            },
            joint: Joint::new(JointKind::Ball, Some(a.id), b.id, frames),
        }
    });
    let joints = joints.collect();
    (bodies, joints)
}

/// The world, what it keeps and what it said, tick by tick.
fn run(executor: Executor) -> Vec<(u64, Vec<ContactEvent>)> {
    let level = hollow();
    let (mut bodies, mut joints) = heap();
    let (mut contacts, mut events, mut step) = (Contacts::new(), Vec::new(), BodyStep::new());
    step.spread(executor);
    let settings = Settings {
        report_threshold: n(1.0),
        ..Settings::default()
    };
    let mut most = 0;
    let ticks = (1..=TICKS).map(|tick| {
        let level = LevelInput {
            level: &level,
            layers: 1,
            friction: n(0.6),
            restitution: N::ZERO,
            piece_ids: None,
            materials: None,
        };
        let world = Joined {
            bodies: &mut bodies,
            joints: &mut joints,
            cars: &mut [],
        };
        events.clear();
        step.step_joined(
            tick,
            &settings,
            world,
            Some(level),
            &mut contacts,
            &mut events,
        )
        .expect("a step");
        most = most.max(step.stats().active_constraints);
        let mut digest = Digest::default();
        for entry in &bodies {
            entry.body.encode(&mut digest);
        }
        for entry in &joints {
            entry.joint.encode(&mut digest);
        }
        contacts.encode(&mut digest);
        (digest.finish(), events.clone())
    });
    let ticks = ticks.collect();
    assert!(most > 400, "{most} contacts are too few to share out");
    ticks
}

#[test]
fn a_step_gives_the_same_bits_whoever_helps_with_it() {
    let alone = run(Executor::serial());
    let shuffled = [1, 2].map(Executor::shuffled);
    for (at, executor) in shuffled
        .into_iter()
        .chain([3, 10].map(Executor::of))
        .enumerate()
    {
        let parts = run(executor).iter().zip(&alone).position(|(a, b)| a != b);
        assert_eq!(parts, None, "crew {at} parts from one hand at this tick");
    }
}
