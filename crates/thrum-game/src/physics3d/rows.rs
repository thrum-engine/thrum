//! The step lends the car and ragdoll queries in their declared order.
//! The limb solver sees only their input values and yields changed poses.
use thrum_dynamics3d::Vector3;

use crate::{
    Collider3d, Entity, Query, Transform3d, Vec3,
    space3d::{coordinates::turn_of, point},
};

use super::{
    body::Body3d,
    cars,
    joints::drive::Joints,
    ragdoll::{Ragdoll, Subject},
};

/// The step's own query, whose references each have a lifetime of their own.
pub(super) type Rows<'t, 'a, 'b, 'c> =
    Query<'t, (Entity, &'a mut Body3d, &'b mut Transform3d, &'c Collider3d)>;

impl Joints<'_> {
    /// Reborrow only the cars changed by the step.
    pub(super) fn place_cars(&mut self, cars: &mut cars::Scratch) {
        for (entity, stepped) in cars.moved(self.cars.iter()) {
            let (_, car) = self.cars.get_mut(entity).expect("a car the step was given");
            *car = stepped;
        }
    }

    pub(super) fn ragdolls<'a>(
        &'a self,
        bodies: &'a Rows<'_, '_, '_, '_>,
    ) -> impl Iterator<Item = Subject<'a>> {
        let limp = self.limp.iter().map(|(entity, doll, at, model)| Subject {
            entity,
            doll,
            at: Some(*at),
            model,
            bodied: false,
        });
        let bodied = self
            .bodied
            .iter()
            .map(move |(entity, doll, model)| Subject {
                entity,
                doll,
                at: bodies.get(entity).map(|(_, _, at, _)| *at),
                model,
                bodied: true,
            });
        limp.chain(bodied)
    }

    pub(super) fn place_ragdoll(
        &mut self,
        rows: &mut Rows<'_, '_, '_, '_>,
        entity: Entity,
        doll: &Ragdoll,
        at: Transform3d,
        bodied: bool,
    ) {
        const GIVEN: &str = "one the step was given";
        if bodied {
            let (_, row, _) = self.bodied.get(entity).expect(GIVEN);
            if row == doll {
                return;
            }
            *self.bodied.get_mut(entity).expect(GIVEN).1 = *doll;
            let (_, body, own, _) = rows.get_mut(entity).expect(GIVEN);
            // It goes along, so that the step does not take the way back into the world for a
            // rule's move and sweep over all that is on it.
            (body.state.position, body.state.turn) = (point(at.position), turn_of(at.rotation));
            (body.state.linear, body.state.angular) = (Vector3::ZERO, Vector3::ZERO);
            body.state.clear_applied();
            body.state.wake();
            body.acceleration = Vec3::ZERO;
            (own.position, own.rotation) = (at.position, at.rotation);
        } else {
            let (_, row, ..) = self.limp.get(entity).expect(GIVEN);
            if row == doll {
                return;
            }
            let (_, row, own, _) = self.limp.get_mut(entity).expect(GIVEN);
            *row = *doll;
            (own.position, own.rotation) = (at.position, at.rotation);
        }
    }
}
