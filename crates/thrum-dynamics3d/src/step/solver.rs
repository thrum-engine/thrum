//! The soft-constraint solver: contact points as rows, sub-steps, friction and bounce.
//!
//! Each sub-step advances velocities, applies the impulses each contact point held last time,
//! solves each contact as a soft constraint, advances positions and relaxes. Bounce is applied
//! at the end of the tick. Contacts are solved in the order they are given, four at a time where that
//! comes to the same (`wide.rs`).
use thrum_core::{profile::Number as N, sim::Crew};
use thrum_sim3d::Vector3;

use super::{
    cars::Cars,
    constraint::{Constraint, Motion, Rates},
    input::Settings,
    joints::Joints,
    wide::Wide,
};
use crate::{Body, BodyKind};

/// Advance `movers`, each a body and its rank in `motions`, through one tick.
pub(super) fn solve<'a>(
    crew: &Crew,
    settings: &Settings,
    rates: &Rates,
    movers: &(impl Iterator<Item = (usize, &'a Body)> + Clone),
    motions: &mut [Motion],
    (constraints, wide): (&mut [Constraint], &mut Wide),
    joints: &mut Joints,
    cars: &mut Cars,
) {
    let h = rates.h;
    for substep in 0..settings.substeps {
        let reverse = substep % 2 == 1;
        for (rank, body) in movers.clone() {
            if body.kind() == BodyKind::Dynamic {
                advance_velocity(&mut motions[rank], body, settings.gravity, h);
            }
        }
        if substep == 0 {
            joints.brace(motions, rates, constraints);
            wide.fill(crew, constraints, motions, rates);
        }
        joints.start(motions, rates, settings.tick, substep == 0);
        wide.warm_start(crew, motions);
        cars.solve(motions, rates);
        wide.solve(crew, motions, rates, true, reverse);
        // Joints come after the contacts, or crates on a hinged platform never come to rest.
        joints.solve(motions, rates, (constraints, wide), true);
        for (rank, _) in movers.clone() {
            motions[rank].advance(h);
        }
        wide.solve(crew, motions, rates, false, reverse);
        joints.solve(motions, rates, (constraints, wide), false);
        joints.add_up(rates);
    }
    wide.finish(crew, constraints, motions);
}

fn advance_velocity(motion: &mut Motion, body: &Body, gravity: Vector3, h: N) {
    let (force, torque) = body.applied();
    if body.linear_damping > N::ZERO {
        let slows = N::ONE + h * body.linear_damping;
        motion.linear = if motion.floor == Vector3::ZERO {
            motion.linear / slows
        } else {
            (motion.linear - motion.floor) / slows + motion.floor
        };
    }
    let push = force * motion.inverse_mass + gravity * body.gravity_scale;
    motion.linear = motion.linear + push * h;
    if body.angular_damping > N::ZERO {
        motion.angular = motion.angular / (N::ONE + h * body.angular_damping);
    }
    if torque != Vector3::ZERO {
        // The torque is in world axes and the body turns under it during the tick.
        let spin = motion.turn.rotate(
            body.local_inverse_inertia()
                .apply(motion.turn.unrotate(torque)),
        );
        motion.angular = motion.angular + spin * h;
    }
}
