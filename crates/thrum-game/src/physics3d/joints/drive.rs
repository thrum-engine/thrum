//! Gather registered joints in step order, then write their new impulses and break events.
use thrum_core::{StableId, profile::Number as N};
use thrum_dynamics3d::{BodyEntry, JointBreak, JointEntry, JointId};

use super::super::{body::Body3d, cars::Car, ragdoll::Ragdoll};
use super::{Ball3d, Bodies, Broke3d, Held, Hinge3d, Jointed, Slide3d, Tether3d, Weld3d};
use crate::{
    Emit, Entity, Num, Query, definition::steps::STEP3D_NAME, physics::motion::refused,
    space3d::from_point,
};

/// What a scene's bodies are fitted with, for its one step: the joints between them and the wheels
/// under them, and the workers that help with it.
///
/// ```
/// use thrum::prelude::*;
/// fn yard(scene: &mut Scene) { scene.rules(physics3d::step); }
/// ```
#[doc(hidden)]
#[derive(crate::Params)]
pub struct Joints<'t> {
    pub(in super::super) work: crate::execution::params::StepWork<'t>,
    hinges: Query<'t, (Entity, &'t mut Hinge3d)>,
    slides: Query<'t, (Entity, &'t mut Slide3d)>,
    balls: Query<'t, (Entity, &'t mut Ball3d)>,
    welds: Query<'t, (Entity, &'t mut Weld3d)>,
    tethers: Query<'t, (Entity, &'t mut Tether3d)>,
    pub(in super::super) cars: Query<'t, (Entity, &'t mut Car)>,
    pub(in super::super) limp: Query<
        't,
        (
            Entity,
            &'t mut Ragdoll,
            &'t mut crate::Transform3d,
            Option<&'t crate::Model>,
        ),
        crate::Without<Body3d>,
    >,
    pub(in super::super) bodied:
        Query<'t, (Entity, &'t mut Ragdoll, Option<&'t crate::Model>), crate::With<Body3d>>,
    broken: Emit<'t, Broke3d>,
    pub(in super::super) workers: crate::execution::workers::Workers,
}

/// What the step keeps of the joints between calls: work, and nothing a later tick depends on.
#[derive(Default)]
pub(in super::super) struct Scratch {
    pub(in super::super) entries: Vec<JointEntry>,
    held: Vec<Held>,
    order: Vec<(StableId, usize, N)>,
    moved: Vec<usize>,
}

/// What to do about a joint that cannot be.
const REMEDY: &str = "A joint needs a Body3d with a Collider3d on its own entity, or on the one that `of` names, and on the one that `to` names. Its axis is not zero, its stops go from the lower to the higher, and no length, strength or friction is below zero.";

/// The scale of the body at a place in the step, and whether an entity's body is out of the world.
type Of<'a> = (&'a dyn Fn(usize) -> N, &'a dyn Fn(Entity) -> bool);

impl Scratch {
    /// Take in every joint, in the order that `write` gives them back.
    pub(in super::super) fn gather(
        &mut self,
        joints: &Joints<'_>,
        bodies: &[BodyEntry],
        scale: impl Fn(usize) -> N,
        away: impl Fn(Entity) -> bool,
    ) -> crate::Result {
        self.entries.clear();
        self.held.clear();
        self.order.clear();
        let of: Of<'_> = (&scale, &away);
        let gathered = self
            .gather_kind(&joints.hinges, bodies, of)
            .and_then(|()| self.gather_kind(&joints.slides, bodies, of))
            .and_then(|()| self.gather_kind(&joints.balls, bodies, of))
            .and_then(|()| self.gather_kind(&joints.welds, bodies, of))
            .and_then(|()| self.gather_kind(&joints.tethers, bodies, of));
        gathered.map_err(|(entity, why)| refused(STEP3D_NAME, Some(entity), &why, REMEDY))
    }

    /// Give back what the step changed, and say what broke.
    pub(in super::super) fn write(&mut self, joints: &mut Joints<'_>, broken: &[JointBreak]) {
        let next = self.write_kind(&mut joints.hinges, 0);
        let next = self.write_kind(&mut joints.slides, next);
        let next = self.write_kind(&mut joints.balls, next);
        let next = self.write_kind(&mut joints.welds, next);
        self.write_kind(&mut joints.tethers, next);
        for broke in broken {
            joints.broken.send(report(broke));
        }
    }

    fn gather_kind<J: Jointed>(
        &mut self,
        joints: &Query<'_, (Entity, &mut J)>,
        bodies: &[BodyEntry],
        (scale, away): Of<'_>,
    ) -> Result<(), (Entity, String)> {
        for (entity, joint) in joints {
            if self.order.is_empty() {
                let places = bodies.iter().enumerate();
                self.order
                    .extend(places.map(|(at, entry)| (entry.id, at, scale(at))));
                self.order.sort_unstable_by_key(|body| body.0);
            }
            let bodies = Bodies {
                entries: bodies,
                order: &self.order,
                away,
            };
            let mut held = *joint.held();
            let refuse = |why: String| (entity, format!("its {}: {why}", J::NAME));
            held.take_hold(entity, &bodies).map_err(refuse)?;
            held.joint.check().map_err(|why| refuse(why.to_string()))?;
            self.held.push(held);
            self.entries.push(JointEntry {
                id: JointId {
                    owner: StableId(entity.0),
                    slot: J::SLOT,
                },
                joint: held.joint,
            });
        }
        Ok(())
    }

    /// Give back one kind of joint, `from` being the place of its first. Returns the next kind's.
    fn write_kind<J: Jointed>(
        &mut self,
        joints: &mut Query<'_, (Entity, &mut J)>,
        from: usize,
    ) -> usize {
        self.moved.clear();
        let mut at = from;
        for (_, joint) in &*joints {
            self.held[at].joint = self.entries[at].joint;
            if *joint.held() != self.held[at] {
                self.moved.push(at);
            }
            at += 1;
        }
        for &moved in &self.moved {
            let owner = Entity(self.entries[moved].id.owner.0);
            let (_, joint) = joints.get_mut(owner).expect("a joint the step was given");
            *joint.held_mut() = self.held[moved];
        }
        at
    }
}

fn report(broke: &JointBreak) -> Broke3d {
    Broke3d {
        entity: Entity(broke.id.owner.0),
        point: from_point(broke.point),
        load: Num(broke.load),
        torque: Num(broke.torque),
    }
}
